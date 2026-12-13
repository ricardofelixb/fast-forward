//! Timeline navigation against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the window fixture, not the piano roll's notes"
)]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, Shape, Vec2,
    pos2, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn outlines(ui: &Window, color: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT && rect.stroke.color == color =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
}

fn cursor(ui: &Window) -> Rect {
    let foreground = Palette::default().visuals().text_color();
    outlines(ui, foreground).next().expect("bar cursor outline")
}

fn focused_pane(ui: &Window) -> Rect {
    outlines(ui, Palette::default().accent())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("focused pane outline")
}

#[test]
fn timeline_arrows_move_whole_bars_and_p_seeks_without_an_edit() {
    let handle = session();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::Tab);
    ui.get_by_label("bar 1");
    ui.key_press(Key::ArrowRight);
    ui.key_press(Key::ArrowRight);
    press(&mut ui, Key::P);
    ui.get_by_label("bar 3");
    assert!((handle.status().transport.position - 8.0).abs() < f64::EPSILON);
    for _ in 0..3 {
        press(&mut ui, Key::ArrowLeft);
    }
    ui.get_by_label("bar 1");
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn the_chosen_clip_covers_repeats_and_follows_the_armed_track_and_live_edits() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "8", "4"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    let foreground = Palette::default().visuals().text_color();
    let outline_count = |ui: &Window| {
        ui.output()
            .shapes
            .iter()
            .filter(|clipped| {
                matches!(&clipped.shape, Shape::Rect(rect)
                    if rect.fill == Color32::TRANSPARENT && rect.stroke.color == foreground
                        && rect.stroke.width.to_bits() == 2.0_f32.to_bits())
            })
            .count()
    };
    let empty = outline_count(&ui);
    ui.key_press(Key::ArrowRight);
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label("bar 3  c1 ×2");
    assert_eq!(outline_count(&ui), empty + 1);
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label("bar 4  c1 ×2");
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label("bar 5");
    assert_eq!(outline_count(&ui), empty);

    press(&mut ui, Key::ArrowLeft);
    press(&mut ui, Key::ArrowDown);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 4");
    let row = ui.get_by_label_contains("t2 ").rect();
    assert!(row.y_range().contains(cursor(&ui).center().y));
    press(&mut ui, Key::ArrowUp);
    ui.get_by_label("bar 4  c1 ×2");
    assert_eq!(handle.status().undo_depth, base);

    execute(&handle.clone(), "clip remove", &["c1"]);
    ui.step();
    ui.get_by_label("bar 4");
    assert_eq!(outline_count(&ui), empty);
}

#[test]
fn zoom_anchors_the_cursor_and_long_navigation_keeps_it_visible() {
    let handle = session();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    for _ in 0..8 {
        ui.key_press(Key::ArrowRight);
    }
    ui.step();
    let before = cursor(&ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Equals);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Equals);
    ui.step();
    let zoomed = cursor(&ui);
    assert!((zoomed.left() - before.left()).abs() < 0.01);
    assert!((zoomed.width() - before.width() * 4.0).abs() < 0.01);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Minus);
    ui.step();
    assert!((cursor(&ui).width() - before.width() * 2.0).abs() < 0.01);

    for _ in 0..200 {
        ui.key_press(Key::ArrowRight);
    }
    ui.step();
    ui.get_by_label("bar 209");
    assert!(focused_pane(&ui).expand(0.5).contains_rect(cursor(&ui)));
    assert_eq!(handle.status().undo_depth, base);
}

fn click(ui: &mut Window, point: Pos2) {
    ui.hover_at(point);
    ui.drag_at(point);
    ui.step();
    ui.drop_at(point);
    ui.run_steps(2);
}

fn wheel(ui: &mut Window, point: Pos2, unit: MouseWheelUnit, delta: Vec2, modifiers: Modifiers) {
    ui.hover_at(point);
    ui.event(Event::MouseWheel {
        unit,
        delta,
        modifiers,
        source: MouseWheelSource::Unknown,
        phase: egui::TouchPhase::Move,
    });
    ui.run_steps(2);
}

#[test]
fn space_plays_from_a_stopped_click_and_resumes_from_the_stop_point() {
    let handle = session();
    let mut ui = frame(&handle);
    let bar = cursor(&ui);
    let ruler_y = ui.get_by_label("bar 1").rect().center().y;
    click(
        &mut ui,
        pos2(bar.center().x + 2.0 * bar.width(), bar.center().y),
    );
    assert!((handle.status().transport.position - 8.0).abs() < f64::EPSILON);
    press(&mut ui, Key::Space);
    assert!(handle.status().transport.playing);
    assert!((8.0..12.0).contains(&handle.status().transport.position));

    click(
        &mut ui,
        pos2(bar.center().x + 3.0 * bar.width(), bar.center().y),
    );
    let transport = handle.status().transport;
    assert!(transport.playing);
    assert!(transport.position < 12.0, "lane click jumped the playhead");
    ui.get_by_label("bar 4");

    click(&mut ui, pos2(bar.center().x + 4.0 * bar.width(), ruler_y));
    assert!((16.0..20.0).contains(&handle.status().transport.position));
    press(&mut ui, Key::Space);
    let stopped = handle.status().transport;
    assert!(!stopped.playing);

    ui.key_press_modifiers(Modifiers::SHIFT, Key::Space);
    ui.step();
    assert_eq!(handle.status().transport, stopped);
    press(&mut ui, Key::Space);
    let resumed = handle.status().transport;
    assert!(resumed.playing);
    assert!((stopped.position..20.0).contains(&resumed.position));
}

#[test]
fn empty_lane_click_sets_the_marker_and_arms_while_ruler_click_only_seeks() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let start = cursor(&ui);
    let lane = ui.get_by_label_contains("t2 ").rect();
    let ruler_y = ui.get_by_label("bar 1").rect().center().y;
    click(
        &mut ui,
        pos2(start.center().x + 2.0 * start.width(), lane.center().y),
    );
    let timeline = focused_pane(&ui);
    assert!((timeline.left() - start.left()).abs() < 1.0);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 3");
    assert!(lane.y_range().contains(cursor(&ui).center().y));
    let transport = handle.status().transport;
    assert!((transport.insert_marker - 8.0).abs() < f64::EPSILON);
    assert!(transport.position.abs() < f64::EPSILON);

    click(
        &mut ui,
        pos2(start.center().x + 4.0 * start.width(), ruler_y),
    );
    let transport = handle.status().transport;
    assert!((transport.position - 16.0).abs() < f64::EPSILON);
    assert!((transport.insert_marker - 8.0).abs() < f64::EPSILON);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 3");
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn clicking_below_tracks_sets_the_marker_without_changing_the_selection() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track arm", &["t2"]);
    let mut ui = frame(&handle);
    let start = cursor(&ui);
    let lane = ui.get_by_label_contains("t2 ").rect();
    execute(&handle, "play", &[]);
    assert!(handle.status().transport.position < 8.0);

    click(
        &mut ui,
        pos2(
            start.center().x + 2.0 * start.width(),
            lane.bottom() + lane.height(),
        ),
    );
    let status = handle.status();
    assert!(status.transport.playing);
    assert!((status.transport.insert_marker - 8.0).abs() < f64::EPSILON);
    assert!(status.transport.position < 8.0);
    assert_eq!(status.armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 1");
}

fn point_at_bar_four(ui: &mut Window) -> Pos2 {
    let start = cursor(ui);
    let point = pos2(start.center().x + 3.0 * start.width(), start.center().y);
    click(ui, point);
    ui.get_by_label("bar 4");
    point
}

#[test]
fn shift_wheel_scrolls_time_and_ctrl_wheel_zooms_around_the_pointer() {
    let handle = session();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let pointer = point_at_bar_four(&mut ui);
    let before = cursor(&ui);
    wheel(
        &mut ui,
        pointer,
        MouseWheelUnit::Line,
        vec2(0.0, 4.0),
        Modifiers::CTRL,
    );
    let zoomed = cursor(&ui);
    assert!(zoomed.width() > before.width());
    assert!((zoomed.center().x - before.center().x).abs() < 0.01);
    wheel(
        &mut ui,
        pointer,
        MouseWheelUnit::Line,
        vec2(0.0, -1.0),
        Modifiers::SHIFT,
    );
    let scrolled = cursor(&ui);
    assert!(scrolled.left() < zoomed.left());
    assert!((scrolled.width() - zoomed.width()).abs() < 0.01);
    ui.get_by_label("bar 4");
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn ctrl_wheel_zooms_by_the_vertical_delta_despite_horizontal_jitter() {
    let zoom = |delta| {
        let mut ui = frame(&session());
        let pointer = point_at_bar_four(&mut ui);
        let before = cursor(&ui).width();
        wheel(
            &mut ui,
            pointer,
            MouseWheelUnit::Point,
            delta,
            Modifiers::CTRL,
        );
        cursor(&ui).width() - before
    };
    let vertical = zoom(vec2(0.0, 40.0));
    assert!(vertical > 0.0);
    assert!((zoom(vec2(0.5, 40.0)) - vertical).abs() < 0.01);
    assert!(zoom(vec2(0.0, -40.0)) < 0.0);
}

#[test]
fn alt_wheel_resizes_track_headers_and_lanes_without_panning_or_editing() {
    let handle = session();
    for _ in 1..4 {
        execute(&handle, "track add", &[]);
    }
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let original = cursor(&ui);
    let pointer = original.center();
    let header = |ui: &Window, label| ui.get_by_label_contains(label).rect();
    let scroll = |ui: &mut Window, unit, delta| {
        wheel(ui, pointer, unit, vec2(0.0, delta), Modifiers::ALT);
    };
    scroll(&mut ui, MouseWheelUnit::Point, original.height());
    let taller = cursor(&ui);
    assert!(taller.height() > original.height());
    assert!((taller.top() - original.top()).abs() < 0.01);
    assert!((taller.width() - original.width()).abs() < 0.01);
    let second = header(&ui, "t2 ");
    assert!((second.top() - taller.bottom()).abs() < 0.01);
    assert!((second.height() - taller.height()).abs() < 0.01);
    click(&mut ui, pos2(pointer.x, second.bottom() - 2.0));
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert!((cursor(&ui).top() - second.top()).abs() < 0.01);

    scroll(&mut ui, MouseWheelUnit::Line, 100.0);
    let upper = header(&ui, "t2 ").height();
    assert!(upper >= taller.height() && upper <= 2.0 * original.height() + 0.01);
    scroll(&mut ui, MouseWheelUnit::Line, 100.0);
    assert!((header(&ui, "t2 ").height() - upper).abs() < 0.01);
    scroll(&mut ui, MouseWheelUnit::Line, -100.0);
    let lower = header(&ui, "t2 ").height();
    assert!(lower < original.height() && lower >= 0.5 * original.height() - 0.01);
    scroll(&mut ui, MouseWheelUnit::Line, -100.0);
    assert!((header(&ui, "t2 ").height() - lower).abs() < 0.01);

    for (delta, bar) in [(-100.0, 2_u8), (100.0, 3)] {
        scroll(&mut ui, MouseWheelUnit::Line, delta);
        click(
            &mut ui,
            pos2(
                pointer.x + f32::from(bar) * original.width(),
                original.top() - 1.0,
            ),
        );
        assert!((handle.status().transport.position - f64::from(bar) * 4.0).abs() < 0.01);
        assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    }
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn alt_wheel_keeps_the_first_visible_track_when_the_selection_is_offscreen() {
    let handle = session();
    for _ in 1..24 {
        execute(&handle, "track add", &[]);
    }
    let mut ui = frame(&handle);
    let pointer = cursor(&ui).center();
    let header = |ui: &Window| ui.get_by_label_contains("t9 ").rect();
    wheel(
        &mut ui,
        pointer,
        MouseWheelUnit::Line,
        vec2(0.0, -8.0),
        Modifiers::NONE,
    );
    assert!(ui.query_by_label_contains("t8 ").is_none());
    let before = header(&ui);
    let mut height = before.height();
    for delta in [-1.0, 1.0] {
        wheel(
            &mut ui,
            pointer,
            MouseWheelUnit::Line,
            vec2(0.0, delta),
            Modifiers::ALT,
        );
        assert!(
            ui.query_by_label_contains("t8 ").is_none(),
            "Alt scroll must not reveal tracks above t9"
        );
        let after = header(&ui);
        assert!((after.top() - before.top()).abs() < 0.01);
        assert!((after.height() - height) * delta > 0.0);
        height = after.height();
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    }
}

#[test]
fn wheel_scrolls_tracks_without_arming_and_j_reveals_the_newly_armed_track() {
    let handle = session();
    for _ in 1..14 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    let list = ui.get_by_label_contains("t1 ").rect().center();
    let timeline = cursor(&ui).center();
    assert!(ui.query_by_label_contains("t14 ").is_none());

    for (pointer, delta, visible, hidden) in [
        (list, -20.0, "t14 ", "t1 "),
        (timeline, 20.0, "t1 ", "t14 "),
        (timeline, -20.0, "t14 ", "t2 "),
    ] {
        wheel(
            &mut ui,
            pointer,
            MouseWheelUnit::Line,
            vec2(0.0, delta),
            Modifiers::NONE,
        );
        ui.step();
        ui.get_by_label_contains(visible);
        assert!(ui.query_by_label_contains(hidden).is_none());
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
        ui.get_by_label("bar 1  c1");
    }

    ui.set_size(vec2(950.0, 600.0));
    ui.step();
    ui.get_by_label_contains("> t1 ");
    wheel(
        &mut ui,
        list,
        MouseWheelUnit::Line,
        vec2(0.0, -20.0),
        Modifiers::NONE,
    );
    assert!(ui.query_by_label_contains("t2 ").is_none());
    press(&mut ui, Key::J);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label_contains("> t2 ");
}

#[test]
fn wheel_scrolls_by_the_dominant_axis_despite_jitter() {
    let handle = session();
    for _ in 1..12 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "track arm", &["t4"]);
    let mut ui = frame(&handle);
    let pointer = point_at_bar_four(&mut ui);
    let before = cursor(&ui);
    let row = ui.get_by_label_contains("t1 ").rect().height();
    wheel(
        &mut ui,
        pointer,
        MouseWheelUnit::Point,
        vec2(0.5, -row),
        Modifiers::NONE,
    );
    let scrolled = cursor(&ui);
    assert!((scrolled.left() - before.left()).abs() < 0.01);
    assert!((before.top() - scrolled.top() - row).abs() < 0.01);

    wheel(
        &mut ui,
        pointer,
        MouseWheelUnit::Point,
        vec2(-20.0, 0.5),
        Modifiers::NONE,
    );
    let panned = cursor(&ui);
    assert!((scrolled.left() - panned.left() - 20.0).abs() < 0.01);
    assert!((scrolled.top() - panned.top()).abs() < 0.01);
}

#[test]
fn prompt_and_unsaved_changes_question_block_timeline_input() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::ArrowRight);
    let before = cursor(&ui);
    let lane = ui.get_by_label_contains("t2 ").rect();
    let point = pos2(before.center().x + before.width(), lane.center().y);
    for (modifiers, key, label) in [
        (Modifiers::NONE, Key::Colon, ":"),
        (Modifiers::CTRL, Key::O, "Unsaved changes:"),
    ] {
        ui.key_press_modifiers(modifiers, key);
        ui.step();
        ui.get_by_label(label);
        press(&mut ui, Key::ArrowRight);
        click(&mut ui, point);
        wheel(
            &mut ui,
            point,
            MouseWheelUnit::Line,
            vec2(0.0, -4.0),
            Modifiers::CTRL,
        );
        ui.get_by_label("bar 2");
        assert_eq!(cursor(&ui), before);
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
        press(&mut ui, Key::Escape);
    }
    assert_eq!(handle.status().undo_depth, base);
}
