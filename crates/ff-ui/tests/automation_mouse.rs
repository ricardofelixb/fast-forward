//! Breakpoint gestures against a real, device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{Point, Ticks};
use ff_engine::SessionHandle;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn key(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn enter_mode(ui: &mut Window) -> Rect {
    key(ui, Key::Tab);
    let color = Palette::default().visuals().text_color();
    let bar = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT && rect.stroke.color == color =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("timeline bar cursor");
    key(ui, Key::E);
    bar
}

fn row(ui: &Window, track: &str) -> Rect {
    ui.get_by_label_contains(&format!("{track} ")).rect()
}

fn volume_y(row: Rect, db: f32) -> f32 {
    row.bottom() - 3.0 - (row.height() - 6.0) * (db + 60.0) / 66.0
}

fn button(ui: &mut Window, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    });
    ui.step();
}

fn point(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2, which: PointerButton, count: usize, mods: Modifiers) {
    ui.event(Event::ModifiersChanged(mods));
    point(ui, pos);
    for _ in 0..count {
        button(ui, pos, which, true, mods);
        button(ui, pos, which, false, mods);
    }
    ui.step();
}

fn points(handle: &SessionHandle, track: &str, target: &str) -> Vec<Point> {
    handle
        .snapshot()
        .track(track)
        .expect("fixture track")
        .automation()
        .iter()
        .find(|lane| lane.target() == target)
        .map_or_else(Vec::new, |lane| lane.points().to_vec())
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn click_on_fade_inserts_without_changing_its_value() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "automation set", &["t2", "volume", "0", "0"]);
    execute(&handle, "automation set", &["t2", "volume", "32", "-60"]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t2");
    let x = bar.left() + 4.0 * bar.width();
    click(
        &mut ui,
        pos2(x, volume_y(lane, -30.0)),
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    let fade = points(&handle, "t2", "volume");
    assert_eq!(fade.len(), 3);
    near(fade[1].beat().beats(), 16.0, 0.0);
    near(fade[1].value(), -30.0, 0.05);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 5");

    ui.run_steps(30);
    click(
        &mut ui,
        pos2(x + bar.width(), volume_y(lane, -37.5) - 10.0),
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    assert_eq!(points(&handle, "t2", "volume"), fade);
    ui.get_by_label("bar 6");
}

fn has_text(ui: &Window, label: &str) -> bool {
    ui.output()
        .shapes
        .iter()
        .any(|clipped| matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == label))
}

#[test]
fn base_line_creates_a_lane_and_points_win_the_hit() {
    let handle = session();
    execute(&handle, "track volume", &["t1", "-6"]);
    execute(&handle, "clip add", &["t1", "0", "8"]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t1");
    let base = pos2(bar.left() + bar.width(), volume_y(lane, -6.0));
    click(&mut ui, base, PointerButton::Primary, 1, Modifiers::NONE);
    let depth = handle.status().undo_depth;
    let points_before = points(&handle, "t1", "volume");
    assert_eq!(points_before.len(), 1);
    assert_eq!(points_before[0].beat(), Ticks::BAR);
    near(points_before[0].value(), -6.0, 0.0);

    ui.run_steps(30);
    key(&mut ui, Key::ArrowRight);
    let near_point = base + vec2(3.0, 3.0);
    click(
        &mut ui,
        near_point,
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    assert_eq!(points(&handle, "t1", "volume"), points_before);
    assert_eq!(handle.status().undo_depth, depth);
    ui.get_by_label("bar 2");
    let foreground = Palette::default().visuals().text_color();
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke == egui::Stroke::new(1.0, foreground)
            && rect.rect.size() == vec2(5.0, 5.0) && rect.rect.center().distance(base) < 0.1)
    }));

    click(&mut ui, base, PointerButton::Secondary, 1, Modifiers::NONE);
    assert_eq!(points(&handle, "t1", "volume"), [] as [Point; 0]);
    click(
        &mut ui,
        pos2(bar.center().x, lane.center().y),
        PointerButton::Secondary,
        1,
        Modifiers::NONE,
    );
    assert!(handle.snapshot().clip("c1").is_ok());
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn double_click_uses_the_row_scale_and_nearest_grid() {
    for (mods, expected_beat, target, expected_value, tolerance) in [
        (Modifiers::NONE, 4.0, "volume", -27.0, 1.5),
        (Modifiers::ALT, 5.0, "volume", -27.0, 1.5),
        (Modifiers::NONE, 4.0, "filter1.cutoff", 632.0, 31.6),
    ] {
        let handle = session();
        let cutoff = target == "filter1.cutoff";
        if cutoff {
            execute(&handle, "track patch", &["t1", "warm-pad"]);
            // Keep the line away from the center so this is an empty-space click.
            execute(&handle, "automation set", &["t1", target, "0", "8000"]);
        }
        let mut ui = frame(&handle);
        let bar = enter_mode(&mut ui);
        if cutoff {
            key(&mut ui, Key::V);
        }
        let lane = row(&ui, "t1");
        let empty = pos2(bar.left() + 1.3 * bar.width(), lane.center().y);
        click(&mut ui, empty, PointerButton::Primary, 2, mods);
        let points = points(&handle, "t1", target);
        assert_eq!(points.len(), 1 + usize::from(cutoff), "{target}");
        let added = points.last().unwrap();
        near(added.beat().beats(), expected_beat, 0.0);
        near(added.value(), expected_value, tolerance);
        assert_eq!(handle.snapshot().track("t1").unwrap().clips(), []);
    }
}

#[test]
fn a_snapped_click_cannot_overwrite_a_point() {
    let handle = session();
    execute(&handle, "automation set", &["t1", "volume", "4", "0"]);
    let before = points(&handle, "t1", "volume");
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t1");
    let same_bar = pos2(bar.left() + 1.25 * bar.width(), volume_y(lane, 0.0));
    click(
        &mut ui,
        same_bar,
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    assert_eq!(points(&handle, "t1", "volume"), before);
    assert!(has_text(&ui, "There is already a breakpoint here."));
}

#[test]
fn modal_and_unresolved_rows_ignore_mouse_edits() {
    let handle = session();
    execute(&handle, "patch new", &["pad", "--from", "warm-pad"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "automation set",
        &["t1", "filter1.cutoff", "4", "200"],
    );
    execute(&handle, "block remove", &["pad", "filter1"]);
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t1");
    let empty = pos2(bar.left() + bar.width(), lane.center().y);
    for modal in [Key::Colon, Key::Q] {
        key(&mut ui, modal);
        ui.get_by_label(if modal == Key::Colon {
            ":"
        } else {
            "unsaved changes: s save, d discard, Esc cancel"
        });
        click(&mut ui, empty, PointerButton::Primary, 2, Modifiers::NONE);
        key(&mut ui, Key::Escape);
        ui.get_by_label("bar 1");
    }
    key(&mut ui, Key::V);
    assert!(has_text(&ui, "filter1.cutoff unresolved"));
    ui.run_steps(30);
    click(&mut ui, empty, PointerButton::Primary, 2, Modifiers::NONE);
    ui.get_by_label("bar 1");
    assert_eq!(handle.status().undo_depth, depth);
    assert_eq!(points(&handle, "t1", "volume"), [] as [Point; 0]);
}

fn press_point(ui: &mut Window, pos: Pos2, mods: Modifiers) {
    ui.event(Event::ModifiersChanged(mods));
    point(ui, pos);
    button(ui, pos, PointerButton::Primary, true, mods);
}

fn release(ui: &mut Window, pos: Pos2, mods: Modifiers) {
    button(ui, pos, PointerButton::Primary, false, mods);
    ui.step();
}

#[test]
fn drag_draws_the_move_before_committing_one_undo_step() {
    let handle = session();
    for (beat, value) in [("4", "-30"), ("20", "-45")] {
        execute(&handle, "automation set", &["t1", "volume", beat, value]);
    }
    let depth = handle.status().undo_depth;
    let before = points(&handle, "t1", "volume");
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t1");
    let from = pos2(bar.left() + bar.width(), volume_y(lane, -30.0));
    let to = pos2(from.x + 2.0 * bar.width(), volume_y(lane, -10.0));
    press_point(&mut ui, from, Modifiers::NONE);
    point(&mut ui, to);
    assert_eq!(points(&handle, "t1", "volume"), before);
    assert_eq!(handle.status().undo_depth, depth);
    let red = Color32::from_rgb(255, 95, 87);
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Path(path) if path.stroke == egui::epaint::PathStroke::new(2.0, red)
            && path.points.iter().any(|point| point.distance(to) < 0.1))
    }));
    assert!(has_text(&ui, "volume -10.0 dB"));
    release(&mut ui, to, Modifiers::NONE);
    let after = points(&handle, "t1", "volume");
    near(after[0].beat().beats(), 12.0, 0.0);
    near(after[0].value(), -10.0, 1e-8);
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(points(&handle, "t1", "volume"), before);
}

#[test]
fn drag_stays_on_its_track_and_within_neighbor_and_value_limits() {
    let handle = session();
    execute(&handle, "track add", &[]);
    for (beat, value) in [("4", "-30"), ("8", "-45")] {
        execute(&handle, "automation set", &["t2", "volume", beat, value]);
    }
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t2");
    let from = pos2(bar.left() + bar.width(), volume_y(lane, -30.0));
    let beyond = pos2(bar.left() + 3.0 * bar.width(), lane.bottom() + 15.0);
    press_point(&mut ui, from, Modifiers::NONE);
    point(&mut ui, beyond);
    release(&mut ui, beyond, Modifiers::NONE);
    let pushed = points(&handle, "t2", "volume");
    assert_eq!(
        pushed[0].beat(),
        Ticks::try_from(8.0)
            .unwrap()
            .checked_sub(Ticks::ONE)
            .unwrap()
    );
    near(pushed[0].value(), -60.0, 0.0);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(points(&handle, "t1", "volume"), [] as [Point; 0]);

    let from = pos2(bar.left() + 2.0 * bar.width(), volume_y(lane, -60.0));
    let left = pos2(bar.left() - 20.0, from.y);
    press_point(&mut ui, from, Modifiers::NONE);
    point(&mut ui, left);
    release(&mut ui, left, Modifiers::NONE);
    let pushed = points(&handle, "t2", "volume");
    assert_eq!(pushed[0].beat(), Ticks::ZERO);
    near(pushed[0].value(), -60.0, 0.0);
}

#[test]
fn shift_drag_adjusts_one_tenth_as_far_and_alt_snaps_to_beats() {
    let mut changes = Vec::new();
    for mods in [Modifiers::ALT, Modifiers::ALT | Modifiers::SHIFT] {
        let handle = session();
        execute(&handle, "automation set", &["t1", "volume", "4", "-30"]);
        let mut ui = frame(&handle);
        let bar = enter_mode(&mut ui);
        let lane = row(&ui, "t1");
        let from = pos2(bar.left() + bar.width(), volume_y(lane, -30.0));
        let to = from + vec2(0.8 * bar.width(), -10.0);
        press_point(&mut ui, from, mods);
        point(&mut ui, to);
        release(&mut ui, to, mods);
        let moved = points(&handle, "t1", "volume")[0];
        near(moved.beat().beats(), 7.0, 0.0);
        changes.push(moved.value() + 30.0);
    }
    near(changes[1], changes[0] / 10.0, 0.051);
}

#[test]
fn escape_and_returning_to_an_off_grid_origin_leave_the_point_unchanged() {
    let handle = session();
    execute(
        &handle,
        "automation set",
        &["t1", "volume", "4.5", "-30.04"],
    );
    let depth = handle.status().undo_depth;
    let before = points(&handle, "t1", "volume");
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t1");
    let from = pos2(bar.left() + 1.125 * bar.width(), volume_y(lane, -30.04));
    let to = from + vec2(bar.width(), 10.0);
    press_point(&mut ui, from, Modifiers::NONE);
    point(&mut ui, to);
    key(&mut ui, Key::Escape);
    release(&mut ui, to, Modifiers::NONE);
    assert_eq!(points(&handle, "t1", "volume"), before);
    assert!(has_text(&ui, "volume -30.0 dB"));

    press_point(&mut ui, from, Modifiers::NONE);
    point(&mut ui, to);
    point(&mut ui, from);
    release(&mut ui, from, Modifiers::NONE);
    assert_eq!(points(&handle, "t1", "volume"), before);
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn hover_reads_the_other_tracks_point_without_arming_it() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "automation set", &["t2", "volume", "8", "-25"]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    assert!(!has_text(&ui, "volume -25.0 dB"));
    let hovered = pos2(
        bar.left() + 2.0 * bar.width(),
        volume_y(row(&ui, "t2"), -25.0),
    );
    point(&mut ui, hovered);
    assert!(has_text(&ui, "volume -25.0 dB"));
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
}
