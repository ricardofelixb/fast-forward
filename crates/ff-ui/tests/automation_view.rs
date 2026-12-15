//! Automation mode against a device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Shape,
    epaint::TextShape, pos2, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn enter_mode(ui: &mut Window) -> Rect {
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
    press(ui, Key::E);
    bar
}

fn click(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        ui.step();
    }
    ui.step();
}

#[test]
fn stopped_automation_lane_clicks_seek_without_editing_points() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "automation set", &["t2", "volume", "9", "0"]);
    let undo = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let row = ui.get_by_label_contains("t2 ").rect();

    // The automation cursor snaps to beat 8, but Arrangement seeks to the start
    // of the clicked bar, beat 4.
    click(
        &mut ui,
        pos2(bar.left() + 1.75 * bar.width(), row.center().y),
    );
    let status = handle.status();
    assert_eq!(status.armed.as_deref(), Some("t2"));
    assert!((status.transport.position - 4.0).abs() < f64::EPSILON);
    ui.get_by_label("bar 3");

    ui.run_steps(30);
    let breakpoint = line(&ui, RED, row).unwrap()[1];
    click(&mut ui, breakpoint);
    let status = handle.status();
    assert!((status.transport.position - 8.0).abs() < f64::EPSILON);
    assert_eq!(status.undo_depth, undo);
}

#[test]
fn stopped_unresolved_automation_lane_click_selects_and_seeks() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "patch new", &["mypad", "--from", "pad"]);
    execute(&handle, "track patch", &["t2", "mypad"]);
    execute(
        &handle,
        "automation set",
        &["t2", "filter1.cutoff", "0", "200"],
    );
    execute(&handle, "block remove", &["mypad", "filter1"]);
    execute(&handle, "track arm", &["t2"]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    press(&mut ui, Key::V);
    assert!(text(&ui, "filter1.cutoff unresolved").is_some());
    execute(&handle, "track arm", &["t1"]);
    ui.step();
    let row = ui.get_by_label_contains("t2 ").rect();

    click(
        &mut ui,
        pos2(bar.left() + 1.75 * bar.width(), row.center().y),
    );
    let status = handle.status();
    assert!((status.transport.position - 4.0).abs() < f64::EPSILON);
    assert_eq!(status.armed.as_deref(), Some("t2"));
}

#[test]
fn playing_automation_lane_click_selects_without_seeking() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "play", &[]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let row = ui.get_by_label_contains("t2 ").rect();

    click(
        &mut ui,
        pos2(bar.left() + 2.25 * bar.width(), row.center().y),
    );
    let status = handle.status();
    assert!(status.transport.playing);
    assert!(status.transport.position < 8.0);
    assert_eq!(status.armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 3");
}

#[test]
fn automation_mode_consumes_clip_edits_until_escape() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::E);
    let undo = handle.status().undo_depth;

    press(&mut ui, Key::Delete);
    press(&mut ui, Key::Num0);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(handle.status().undo_depth, undo);

    press(&mut ui, Key::Escape);
    press(&mut ui, Key::Delete);
    assert!(handle.snapshot().clip("c1").is_err());
    assert_eq!(handle.status().undo_depth, undo + 1);
}

#[test]
fn help_lists_automation_keys_and_pointer_gestures() {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::E);
    press(&mut ui, Key::Questionmark);
    for label in [
        "Automation mode",
        "Next automation target",
        "Envelope click",
        "Add point",
        "Point drag",
        "Move point; Ctrl snaps to beats",
        "Point right-click",
        "Remove point",
    ] {
        ui.get_by_label(label);
    }
}

const RED: Color32 = Color32::from_rgb(255, 95, 87);
const MUTED: Color32 = Color32::from_rgb(74, 74, 74);

fn text<'a>(ui: &'a Window, label: &str) -> Option<&'a TextShape> {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == label => Some(text),
            _ => None,
        })
}

fn line(ui: &Window, color: Color32, row: Rect) -> Option<&[Pos2]> {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Path(path)
                if path.stroke == egui::epaint::PathStroke::new(2.0, color)
                    && row.y_range().contains(path.points[0].y) =>
            {
                Some(path.points.as_slice())
            }
            _ => None,
        })
}

fn fills(ui: &Window, color: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(rect) if rect.fill == color && rect.stroke.is_empty() => Some(rect.rect),
            _ => None,
        })
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
}

#[test]
fn volume_envelopes_dim_clips_and_reflect_live_changes() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track volume", &["t2", "-6"]);
    execute(&handle, "clip add", &["t1", "0", "8"]);
    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    execute(&handle, "clip loop", &["c1", "4"]);
    let mut ui = frame(&handle);
    let t1 = ui.get_by_label_contains("> t1 ").rect();
    let t2 = ui.get_by_label_contains("t2 ").rect();
    let palette = Palette::default();
    let color = palette.track_colour("t1");
    let colors = [
        color,
        palette.mix(color, 0.28),
        palette.mix(color, 0.55),
        palette.mix(color, 0.16),
    ];
    let clip_fills = |ui: &Window, dim| {
        colors.map(|color| {
            fills(ui, if dim { palette.mix(color, 0.35) } else { color })
                .filter(|rect| rect.left() >= t1.right() && t1.y_range().contains(rect.center().y))
                .collect::<Vec<_>>()
        })
    };
    let original = clip_fills(&ui, false);
    let strip = original[0][0];
    let db_y = |row: Rect, db: f32| row.bottom() - 3.0 - (row.height() - 6.0) * (db + 60.0) / 66.0;
    let set = |beat, value| execute(&handle, "automation set", &["t1", "volume", beat, value]);
    set("0", "0");
    set("32", "-60");
    ui.step();
    assert!(line(&ui, RED, t1).is_none());
    assert_eq!(clip_fills(&ui, false), original);
    assert_eq!(text(&ui, "0.0 dB").unwrap().fallback_color, RED);
    assert_ne!(text(&ui, "-6.0 dB").unwrap().fallback_color, RED);

    press(&mut ui, Key::E);
    let points = line(&ui, RED, t1).expect("volume fade");
    let end = strip.left() + 4.0 * strip.width();
    near(points[0].x, strip.left());
    near(points[0].y, db_y(t1, 0.0));
    let last_point = points[points.len() - 2];
    near(last_point.x, end);
    near(last_point.y, db_y(t1, -60.0));
    near(points.last().unwrap().y, last_point.y);
    let squares: Vec<_> = fills(&ui, RED)
        .filter(|rect| rect.size() == vec2(5.0, 5.0))
        .collect();
    assert_eq!(squares.len(), 2);
    near(squares[1].center().x, last_point.x);
    let base = line(&ui, MUTED, t2).expect("base volume");
    assert_eq!(base.len(), 2);
    for point in base {
        near(point.y, db_y(t2, -6.0));
    }
    assert_eq!(clip_fills(&ui, true), original);
    assert_eq!(text(&ui, "c1 ×4").unwrap().fallback_color, MUTED);
    assert!(text(&ui, "volume 0.0 dB").is_some());

    press(&mut ui, Key::E);
    assert!(line(&ui, RED, t1).is_none());
    assert_eq!(clip_fills(&ui, false), original);
    press(&mut ui, Key::E);
    ui.event(Event::PointerMoved(strip.center()));
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(-strip.width() * 2.0, 0.0),
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
    let points = line(&ui, RED, t1).unwrap();
    near(points[0].x, strip.left());
    near(points[0].y, db_y(t1, -30.0));
    assert!(points[2].x > points[1].x);
    near(points[2].y, points[1].y);

    set("32", "-24");
    ui.step();
    near(line(&ui, RED, t1).unwrap()[0].y, db_y(t1, -12.0));
    execute(&handle, "automation enable", &["t1", "volume", "off"]);
    ui.step();
    assert!(line(&ui, RED, t1).is_none());
    near(line(&ui, MUTED, t1).unwrap()[0].y, db_y(t1, -12.0));
    assert_eq!(
        fills(&ui, MUTED)
            .filter(|rect| rect.size() == vec2(5.0, 5.0))
            .count(),
        1
    );
    assert_ne!(text(&ui, "0.0 dB").unwrap().fallback_color, RED);
    assert!(text(&ui, "volume 0.0 dB off").is_some());
}

#[test]
fn cutoff_uses_its_scale_and_a_missing_block_remains_selectable() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "automation set",
        &["t1", "filter1.cutoff", "0", "200"],
    );
    execute(
        &handle,
        "automation set",
        &["t1", "filter1.cutoff", "32", "8000"],
    );
    let mut ui = frame(&handle);
    press(&mut ui, Key::E);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let t2 = ui.get_by_label_contains("t2 ").rect();
    let t2_volume = line(&ui, MUTED, t2)
        .expect("other track base volume")
        .to_vec();
    press(&mut ui, Key::V);
    let points = line(&ui, RED, row).unwrap();
    let middle_hz = (20.0_f32 * 20_000.0).sqrt();
    let fraction = (middle_hz / 200.0).ln() / 40.0_f32.ln();
    near(
        egui::lerp(points[0].y..=points[1].y, fraction),
        row.center().y,
    );
    for _ in 0..4 {
        press(&mut ui, Key::ArrowRight);
    }
    assert!(text(&ui, "filter1.cutoff 1265 Hz").is_some());
    assert_eq!(line(&ui, MUTED, t2), Some(t2_volume.as_slice()));
    press(&mut ui, Key::V);
    assert!(text(&ui, "volume 0.0 dB").is_some());

    execute(&handle, "patch new", &["mypad", "--from", "pad"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    execute(&handle, "block remove", &["mypad", "filter1"]);
    press(&mut ui, Key::V);
    assert!(text(&ui, "filter1.cutoff unresolved").is_some());
    assert!(line(&ui, RED, row).is_none() && line(&ui, MUTED, row).is_none());
}
