//! Timeline pointer gestures against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the timeline, not the roll fixture's notes"
)]
mod roll;
#[path = "fixtures/track_colour.rs"]
mod track_colours;

use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};
use track_colours::track_colour;

type Window = Harness<'static, Option<App>>;

fn outlines(ui: &Window, color: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output().shapes.iter().filter_map(move |clipped| {
        let Shape::Rect(rect) = &clipped.shape else {
            return None;
        };
        (rect.fill == Color32::TRANSPARENT && rect.stroke.color == color).then_some(rect.rect)
    })
}

fn bar_cursor(ui: &Window) -> Rect {
    outlines(ui, Palette::default().visuals().text_color())
        .next()
        .expect("timeline bar cursor")
}

fn lane_y(ui: &Window, track: &str) -> f32 {
    ui.get_by_label_contains(&format!("{track} "))
        .rect()
        .center()
        .y
}

fn strip_y(ui: &Window, track: &str) -> f32 {
    ui.get_by_label_contains(&format!("{track} ")).rect().top() + 6.0
}

fn button(ui: &mut Window, pos: Pos2, button: PointerButton, pressed: bool) {
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

fn point(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2, which: PointerButton, count: usize) {
    point(ui, pos);
    for _ in 0..count {
        button(ui, pos, which, true);
        button(ui, pos, which, false);
    }
    ui.step();
}

#[test]
fn double_click_adds_a_bar_then_focuses_the_roll_on_the_clip() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + 2.0 * bar.width(), lane_y(&ui, "t2"));
    click(&mut ui, pos, PointerButton::Primary, 2);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(clip.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.get_by_label("bar 3  c1");

    ui.run_steps(30);
    click(&mut ui, pos, PointerButton::Primary, 2);
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.key_press(Key::Enter);
    ui.step();
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 1);
}

#[test]
fn delete_on_an_empty_bar_after_arming_another_track_removes_that_track() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "8"]);
    execute(&handle, "clip add", &["t2", "0", "4"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + bar.width(), lane_y(&ui, "t1"));
    click(&mut ui, pos, PointerButton::Primary, 2);
    ui.get_by_label("bar 2  c1");
    for key in [Key::Tab, Key::ArrowDown, Key::Delete] {
        ui.key_press(key);
        ui.step();
    }

    // Bar 2 is empty on t2, so Delete falls back to the track, not to c1.
    let project = handle.snapshot();
    assert!(project.clip("c1").is_ok());
    assert!(project.track("t2").is_err());
    assert_eq!(project.tracks().len(), 1);
}

#[test]
fn enter_selects_a_new_clip_after_deleting_the_mouse_selection() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "8"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + bar.width(), lane_y(&ui, "t1"));
    click(&mut ui, pos, PointerButton::Primary, 2);
    ui.get_by_label("bar 2  c1");
    for key in [Key::Escape, Key::Delete, Key::Enter, Key::Enter] {
        ui.key_press(key);
        ui.step();
    }

    let project = handle.snapshot();
    let (_, clip) = project.clip("c2").unwrap();
    assert_eq!(clip.start(), Ticks::BAR);
    assert_eq!(clip.notes().len(), 1, "Enter should reach the piano roll");
    ui.get_by_label("bar 2  c2");
}

#[test]
fn automation_mode_keeps_clip_pointer_gestures_read_only() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let inside = pos2(bar.center().x, lane_y(&ui, "t1"));
    let empty = inside + vec2(bar.width(), 0.0);
    ui.key_press(Key::E);
    ui.step();
    ui.get_by_label("bar 1");
    let before = handle.status().undo_depth;
    begin_drag(&mut ui, inside, empty);
    release(&mut ui, empty);
    click(&mut ui, inside, PointerButton::Secondary, 1);
    assert!(handle.status().transport.position.abs() < f64::EPSILON);
    click(&mut ui, empty, PointerButton::Primary, 1);
    assert!((handle.status().transport.position - 4.0).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, before);
    assert!(handle.snapshot().clip("c1").is_ok());
}

#[test]
fn stopped_clip_click_selects_and_seeks_and_right_click_only_removes_clips() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t2", "5", "3"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + bar.width(), lane_y(&ui, "t2"));
    point(&mut ui, pos);
    button(&mut ui, pos, PointerButton::Primary, true);
    assert!(handle.status().transport.position.abs() < f64::EPSILON);
    release(&mut ui, pos);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base);
    assert!((handle.status().transport.position - 4.0).abs() < f64::EPSILON);
    ui.get_by_label("bar 2  c1");

    let empty = pos + vec2(bar.width(), 0.0);
    click(&mut ui, empty, PointerButton::Secondary, 1);
    assert_eq!(handle.status().undo_depth, base);
    ui.get_by_label("bar 2  c1");
    click(&mut ui, pos, PointerButton::Secondary, 1);
    assert_eq!(handle.status().undo_depth, base + 1);
    assert!(handle.snapshot().clip("c1").is_err());
    assert!((handle.status().transport.position - 4.0).abs() < f64::EPSILON);
}

#[test]
fn playing_clip_click_selects_without_seeking() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t2", "5", "3"]);
    execute(&handle, "play", &[]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + bar.width(), lane_y(&ui, "t2"));
    click(&mut ui, pos, PointerButton::Primary, 1);
    let status = handle.status();
    assert!(status.transport.playing);
    assert!(status.transport.position < 4.0);
    assert_eq!(status.armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 2  c1");
}

fn begin_drag(ui: &mut Window, from: Pos2, to: Pos2) {
    point(ui, from);
    button(ui, from, PointerButton::Primary, true);
    point(ui, to);
    ui.step();
}

fn release(ui: &mut Window, to: Pos2) {
    button(ui, to, PointerButton::Primary, false);
    ui.step();
}

fn has_outline(ui: &Window, color: Color32, left: f32, right: f32, y: f32) -> bool {
    outlines(ui, color).any(|rect| {
        (rect.left() - left).abs() < 0.5
            && (rect.right() - right).abs() < 0.5
            && rect.y_range().contains(y)
    })
}

#[test]
fn title_strip_drag_moves_clip_and_notes_without_seeking() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    execute(&handle, "seek", &["16"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x, strip_y(&ui, "t1"));
    let to = from + vec2(2.0 * bar.width(), 0.0);
    begin_drag(&mut ui, from, to);
    let accent = Palette::default().accent();
    assert!(has_outline(
        &ui,
        accent,
        bar.left() + 2.0 * bar.width(),
        bar.left() + 3.0 * bar.width(),
        from.y
    ));
    let fill = track_colour("t1");
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.fill == fill && rect.rect.contains(from))
    }));
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::ZERO);
    assert_eq!(handle.status().undo_depth, base);
    assert!((handle.status().transport.position - 16.0).abs() < f64::EPSILON);

    release(&mut ui, to);
    assert!((handle.status().transport.position - 16.0).abs() < f64::EPSILON);
    let project = handle.snapshot();
    let (_, clip) = project.clip("c1").unwrap();
    assert_eq!(clip.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.end(), Ticks::try_from(12.0).unwrap());
    assert_eq!(clip.notes()[0].start(), Ticks::try_from(9.0).unwrap());
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.get_by_label("bar 3  c1");
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::ZERO);
}

#[test]
fn alt_drag_previews_and_duplicates_the_title_strip_in_one_undo_step() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x, strip_y(&ui, "t1"));
    let to = from + vec2(2.0 * bar.width(), 0.0);
    ui.event(Event::ModifiersChanged(Modifiers::ALT));
    begin_drag(&mut ui, from, to);
    assert_eq!(
        ui.output().platform_output.cursor_icon,
        egui::CursorIcon::Copy
    );
    assert!(has_outline(
        &ui,
        Palette::default().accent(),
        bar.left() + 2.0 * bar.width(),
        bar.left() + 3.0 * bar.width(),
        from.y,
    ));
    assert_eq!(handle.status().undo_depth, base);
    release(&mut ui, to);

    let project = handle.snapshot();
    let original = project.clip("c1").unwrap().1;
    let duplicate = project.clip("c2").unwrap().1;
    assert_eq!(original.start(), Ticks::ZERO);
    assert_eq!(duplicate.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(duplicate.notes()[0].start(), Ticks::try_from(9.0).unwrap());
    assert_ne!(duplicate.notes()[0].id(), original.notes()[0].id());
    assert_eq!(handle.status().undo_depth, base + 1);
    execute(&handle, "undo", &[]);
    assert!(handle.snapshot().clip("c2").is_err());
}

#[test]
fn dragging_empty_timeline_space_does_not_seek() {
    let handle = session();
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let lane = ui.get_by_label_contains("t1 ").rect();
    for y in [lane.center().y, lane.bottom() + lane.height()] {
        let from = pos2(bar.center().x + bar.width(), y);
        let to = from + vec2(bar.width(), 0.0);
        begin_drag(&mut ui, from, to);
        assert!(handle.status().transport.position.abs() < f64::EPSILON);
        release(&mut ui, to);
        assert!(handle.status().transport.position.abs() < f64::EPSILON);
    }
}

#[test]
fn cross_lane_drag_arms_the_destination_only_after_release() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let x = bar_cursor(&ui).center().x;
    let from = pos2(x, strip_y(&ui, "t1"));
    let to = pos2(x, strip_y(&ui, "t2"));
    begin_drag(&mut ui, from, to);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    release(&mut ui, to);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.get_by_label("bar 1  c1");
}

#[test]
fn overlapping_esc_and_return_to_origin_drags_do_not_edit() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t1", "8", "4"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x, strip_y(&ui, "t1"));
    let overlap = from + vec2(2.0 * bar.width(), 0.0);
    let valid = from + vec2(bar.width(), 0.0);
    let muted = Palette::default().visuals().window_stroke.color;
    begin_drag(&mut ui, from, overlap);
    assert!(has_outline(
        &ui,
        muted,
        bar.left() + 2.0 * bar.width(),
        bar.left() + 3.0 * bar.width(),
        from.y
    ));
    release(&mut ui, overlap);
    assert_eq!(handle.status().undo_depth, base);

    begin_drag(&mut ui, from, valid);
    ui.key_press(Key::Escape);
    ui.step();
    ui.step();
    assert!(!has_outline(
        &ui,
        Palette::default().accent(),
        bar.right(),
        bar.right() + bar.width(),
        from.y
    ));
    release(&mut ui, valid);
    assert_eq!(handle.status().undo_depth, base);

    begin_drag(&mut ui, from, valid);
    point(&mut ui, from);
    release(&mut ui, from);
    assert_eq!(handle.status().undo_depth, base);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::ZERO);
}

#[test]
fn keyboard_moves_keep_the_clip_selected_after_a_beat_snapped_drag() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    let y = lane_y(&ui, "t1");
    let left = bar_cursor(&ui).left();
    point(&mut ui, pos2(left, y));
    ui.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 12.0),
        modifiers: Modifiers::CTRL,
        source: egui::MouseWheelSource::Wheel,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
    ui.step();
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x, strip_y(&ui, "t1"));
    let to = from + vec2(1.2 * bar.width() / 4.0, 0.0);
    ui.event(Event::ModifiersChanged(Modifiers::CTRL));
    begin_drag(&mut ui, from, to);
    ui.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 12.0),
        modifiers: Modifiers::CTRL,
        source: egui::MouseWheelSource::Wheel,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
    assert_eq!(bar_cursor(&ui).width(), bar.width());
    release(&mut ui, to);
    assert_eq!(
        handle.snapshot().clip("c1").unwrap().1.start(),
        Ticks::try_from(1.0).unwrap()
    );
    ui.get_by_label("bar 1  c1");

    for (start, bar) in [(5.0, 2), (9.0, 3)] {
        ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
        ui.step();
        assert_eq!(
            handle.snapshot().clip("c1").unwrap().1.start(),
            Ticks::try_from(start).unwrap()
        );
        assert!(
            ui.query_by_label(&format!("bar {bar}  c1")).is_some(),
            "clip c1 should stay selected at beat {start}"
        );
    }
}

#[test]
fn right_edge_previews_resizing_and_clamps_to_one_bar() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let y = lane_y(&ui, "t1");
    let from = pos2(bar.right() - 1.0, y);
    let to = from + vec2(bar.width(), 0.0);
    let base = handle.status().undo_depth;
    point(&mut ui, from);
    assert_eq!(
        ui.output().platform_output.cursor_icon,
        egui::CursorIcon::ResizeHorizontal
    );
    begin_drag(&mut ui, from, to);
    assert!(has_outline(
        &ui,
        Palette::default().accent(),
        bar.left(),
        bar.right() + bar.width(),
        y
    ));
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.length(), Ticks::BAR);
    assert_eq!(handle.status().undo_depth, base);
    release(&mut ui, to);
    let snapshot = handle.snapshot();
    let clip = snapshot.clip("c1").unwrap().1;
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(clip.span(), Ticks::try_from(8.0).unwrap());
    assert_eq!(handle.status().undo_depth, base + 1);

    let before_start = pos2(bar.left() - bar.width(), y);
    begin_drag(&mut ui, to, before_start);
    release(&mut ui, before_start);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.span(), Ticks::BAR);
    assert_eq!(handle.status().undo_depth, base + 2);
}

#[test]
fn dragging_left_cannot_lengthen_a_clip_shorter_than_the_snap_grid() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "2"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x - 1.0, lane_y(&ui, "t1"));
    let to = from - vec2(bar.width() / 4.0, 0.0);
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    assert_eq!(
        handle.snapshot().clip("c1").unwrap().1.span(),
        Ticks::try_from(2.0).unwrap()
    );
}

#[test]
fn shrinking_past_a_note_hides_it_without_removing_it() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "8"]);
    execute(&handle, "note add", &["t1", "C4", "6", "1"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let y = lane_y(&ui, "t1");
    let from = pos2(bar.right() + bar.width() - 1.0, y);
    let to = from - vec2(bar.width(), 0.0);
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(clip.length(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.span(), Ticks::BAR);
    assert_eq!(clip.notes().len(), 1);
    assert!(track.sounding_note("n1", 0).is_none());
    assert_eq!(handle.status().undo_depth, base + 1);
}

#[test]
fn shrinking_a_clip_keeps_it_selected_after_double_clicking_near_its_end() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let edge = pos2(bar.right() - 1.0, lane_y(&ui, "t1"));
    click(&mut ui, edge, PointerButton::Primary, 2);
    ui.get_by_label("bar 1  c1");

    let edge = pos2(edge.x, lane_y(&ui, "t1"));
    let to = edge - vec2(bar.width() / 2.0, 0.0);
    ui.event(Event::ModifiersChanged(Modifiers::CTRL));
    begin_drag(&mut ui, edge, to);
    release(&mut ui, to);
    assert_eq!(
        handle.snapshot().clip("c1").unwrap().1.span(),
        Ticks::try_from(2.0).unwrap()
    );
    assert!(ui.query_by_label("bar 1  c1").is_some());
}

#[test]
fn ctrl_resizing_the_last_repeat_adds_a_partial_pass() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let y = lane_y(&ui, "t1");
    let from = pos2(bar.right() + bar.width() - 1.0, y);
    let to = from + vec2(2.4 * bar.width() / 4.0, 0.0);
    ui.event(Event::ModifiersChanged(Modifiers::CTRL));
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    let project = handle.snapshot();
    let (_, clip) = project.clip("c1").unwrap();
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(clip.end(), Ticks::try_from(10.0).unwrap());
    assert_eq!(clip.loops(), 3);
    assert_eq!(handle.status().undo_depth, base + 1);
}

#[test]
fn prompt_blocks_double_click_in_a_lane() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let pos = pos2(bar_cursor(&ui).center().x, lane_y(&ui, "t2"));
    ui.key_press(Key::Colon);
    ui.step();
    ui.get_by_label(":");
    click(&mut ui, pos, PointerButton::Primary, 2);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.status().undo_depth, base);
    assert!(handle.snapshot().clip("c1").is_err());
}

#[test]
fn clip_copy_pastes_a_snapshot_at_the_playhead_not_the_bar_cursor() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.center().x, lane_y(&ui, "t1"));
    click(&mut ui, from, PointerButton::Primary, 1);
    let base = handle.status().undo_depth;
    ui.key_press_modifiers(Modifiers::CTRL, Key::C);
    ui.step();
    assert_eq!(handle.status().undo_depth, base);
    assert!(!handle.status().click);
    execute(&handle, "clip remove", &["c1"]);

    click(
        &mut ui,
        from + vec2(2.0 * bar.width(), 0.0),
        PointerButton::Primary,
        1,
    );
    ui.key_press(Key::ArrowRight);
    ui.step();
    execute(&handle, "seek", &["28.5"]);
    ui.key_press_modifiers(Modifiers::CTRL, Key::V);
    ui.step();
    let project = handle.snapshot();
    let (track, clip) = project.clip("c2").unwrap();
    assert_eq!(track.id(), "t1");
    assert_eq!(clip.start(), Ticks::try_from(28.5).unwrap());
    assert_eq!(clip.loops(), 2);
    assert_eq!(clip.notes()[0].id(), "n2");
    assert_eq!(clip.notes()[0].start(), Ticks::try_from(29.5).unwrap());
    assert_eq!(handle.status().undo_depth, base + 2);

    ui.key_press(Key::C);
    ui.step();
    assert!(handle.status().click);
}

#[test]
fn ctrl_e_splits_only_selected_clips_containing_the_playhead_in_one_step() {
    let handle = session();
    for _ in 0..3 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t2", "0", "8"]);
    execute(&handle, "clip add", &["t3", "0", "8"]);
    execute(&handle, "clip add", &["t4", "0", "8"]);
    let mut ui = frame(&handle);
    let x = bar_cursor(&ui).center().x;
    let click_lane = |ui: &mut _, lane| {
        let at = pos2(x, lane_y(ui, lane));
        click(ui, at, PointerButton::Primary, 1);
    };
    click_lane(&mut ui, "t1");
    ui.event(Event::ModifiersChanged(Modifiers::SHIFT));
    click_lane(&mut ui, "t2");
    click_lane(&mut ui, "t3");
    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    execute(&handle, "seek", &["4"]);
    ui.key_press_modifiers(Modifiers::CTRL, Key::E);
    ui.step();
    let project = handle.snapshot();
    for (track, count) in [("t1", 1), ("t2", 2), ("t3", 2), ("t4", 1)] {
        let clips = project.track(track).unwrap().clips();
        assert_eq!(clips.len(), count, "{track}");
        if count == 2 {
            assert_eq!(clips[0].end(), Ticks::BAR);
            assert_eq!(clips[1].start(), Ticks::BAR);
        }
    }
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn shift_selected_clips_keep_timing_and_track_gaps_when_cut_and_pasted() {
    let handle = session();
    for _ in 0..3 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "clip add", &["t3", "0", "4"]);
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let lower = pos2(bar.center().x, lane_y(&ui, "t3"));
    let upper = pos2(bar.center().x + bar.width(), lane_y(&ui, "t1"));
    click(&mut ui, lower, PointerButton::Primary, 1);
    ui.event(Event::ModifiersChanged(Modifiers::SHIFT));
    click(&mut ui, upper, PointerButton::Primary, 1);
    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    let base = handle.status().undo_depth;
    ui.key_press(Key::Num0);
    ui.step();
    for id in ["c1", "c2"] {
        assert!(handle.snapshot().clip(id).unwrap().1.muted());
    }
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    for id in ["c1", "c2"] {
        assert!(!handle.snapshot().clip(id).unwrap().1.muted());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::X);
    ui.step();
    assert!(handle.snapshot().clip("c1").is_err());
    assert!(handle.snapshot().clip("c2").is_err());
    assert_eq!(handle.status().undo_depth, base + 1);

    let target = pos2(bar.center().x + 3.0 * bar.width(), lane_y(&ui, "t2"));
    click(&mut ui, target, PointerButton::Primary, 1);
    ui.event(Event::Paste("unrelated text".into()));
    ui.step();
    let project = handle.snapshot();
    for (id, lane, beat) in [("c3", "t2", 16.0), ("c4", "t4", 12.0)] {
        let (track, clip) = project.clip(id).unwrap();
        assert_eq!(track.id(), lane);
        assert_eq!(clip.start(), Ticks::try_from(beat).unwrap());
    }
    assert_eq!(handle.status().undo_depth, base + 2);
    execute(&handle, "undo", &[]);
    assert!(handle.snapshot().clip("c3").is_err());
    assert!(handle.snapshot().clip("c4").is_err());
}

#[test]
fn body_drag_selects_time_range_across_tracks_and_esc_clears_it() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "12"]);
    execute(&handle, "clip add", &["t2", "0", "12"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let accent = Palette::default().accent();
    let y1 = lane_y(&ui, "t1");
    let y2 = lane_y(&ui, "t2");
    let from = pos2(bar.left() + bar.width() + 2.0, y1);
    let to = pos2(bar.left() + 2.0 * bar.width() + 2.0, y2);
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);

    // Dragging the body must not move clips or create undo steps.
    assert_eq!(handle.status().undo_depth, base);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::ZERO);
    assert_eq!(handle.snapshot().clip("c2").unwrap().1.start(), Ticks::ZERO);
    // Selection overlay appears on both track bodies from bar 2 to bar 3.
    let left = bar.left() + bar.width();
    let right = bar.left() + 2.0 * bar.width();
    assert!(has_outline(&ui, accent, left, right, y1));
    assert!(has_outline(&ui, accent, left, right, y2));

    // Esc clears the time-range selection.
    ui.key_press(Key::Escape);
    ui.step();
    assert!(!has_outline(&ui, accent, left, right, y1));
    assert!(!has_outline(&ui, accent, left, right, y2));

    // Clicking title strip clears an active time-range selection and selects the whole clip.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    assert!(has_outline(&ui, accent, left, right, y1));
    let strip1 = pos2(bar.center().x, strip_y(&ui, "t1"));
    click(&mut ui, strip1, PointerButton::Primary, 1);
    assert!(!has_outline(&ui, accent, left, right, y1));
    ui.get_by_label("bar 1  c1");

    // Clicking body clears an active time-range selection and keeps playhead positioning.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    assert!(has_outline(&ui, accent, left, right, y1));
    click(
        &mut ui,
        pos2(bar.center().x + 2.0 * bar.width(), y1),
        PointerButton::Primary,
        1,
    );
    assert!(!has_outline(&ui, accent, left, right, y1));
    assert!((handle.status().transport.position - 8.0).abs() < f64::EPSILON);
}

#[test]
fn time_range_ctrl_e_splits_both_edges_and_selects_the_slices() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "12"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    execute(&handle, "note add", &["t1", "E4", "5", "1"]);
    execute(&handle, "note add", &["t1", "G4", "9", "1"]);
    execute(&handle, "clip add", &["t2", "0", "12"]);
    execute(&handle, "note add", &["t2", "D4", "6", "1"]);
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.left() + bar.width() + 2.0, lane_y(&ui, "t1"));
    let to = pos2(bar.left() + 2.0 * bar.width() + 2.0, lane_y(&ui, "t2"));
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);

    ui.key_press_modifiers(Modifiers::CTRL, Key::E);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    let project = handle.snapshot();
    for track_id in ["t1", "t2"] {
        let clips = project.track(track_id).unwrap().clips();
        assert_eq!(clips.len(), 3, "{track_id}");
        assert_eq!(clips[0].start(), Ticks::ZERO);
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].end(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[2].start(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[2].end(), Ticks::try_from(12.0).unwrap());
    }

    // The newly split middle slices are now selected, so 0 mutes only them.
    ui.key_press(Key::Num0);
    ui.step();
    let project = handle.snapshot();
    for track_id in ["t1", "t2"] {
        let clips = project.track(track_id).unwrap().clips();
        assert!(!clips[0].muted(), "{track_id} left");
        assert!(clips[1].muted(), "{track_id} middle");
        assert!(!clips[2].muted(), "{track_id} right");
    }

    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn time_range_delete_and_mute_operate_only_on_the_selected_slice_in_one_undo_step() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "12"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    execute(&handle, "note add", &["t1", "D4", "3", "3"]);
    execute(&handle, "note add", &["t1", "G4", "9", "1"]);
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let y = lane_y(&ui, "t1");
    let from = pos2(bar.left() + bar.width() + 2.0, y);
    let to = pos2(bar.left() + 2.0 * bar.width() + 2.0, y);

    // 0 isolates [4, 8) and mutes only that slice in one undo step.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    ui.key_press(Key::Num0);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 3);
        assert!(!clips[0].muted());
        assert!(clips[1].muted());
        assert!(!clips[2].muted());
    }
    // Pressing 0 again unmutes the slice cleanly.
    ui.key_press(Key::Num0);
    ui.step();
    assert!(!handle.snapshot().track("t1").unwrap().clips()[1].muted());
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);

    // Delete removes only [4, 8) and keeps outer remainders with cropped notes in one undo step.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    ui.key_press(Key::Delete);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].start(), Ticks::ZERO);
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[0].notes().len(), 2);
        assert_eq!(clips[0].notes()[1].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[1].end(), Ticks::try_from(12.0).unwrap());
        assert_eq!(clips[1].notes().len(), 1);
        assert_eq!(clips[1].notes()[0].start(), Ticks::try_from(9.0).unwrap());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn time_range_copy_cut_paste_and_duplicate_preserve_notes_and_track_offsets() {
    let handle = session();
    for _ in 0..3 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "clip add", &["t1", "0", "12"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    execute(&handle, "note add", &["t1", "E4", "5", "1"]);
    execute(&handle, "note add", &["t1", "G4", "9", "1"]);
    execute(&handle, "clip add", &["t2", "0", "12"]);
    execute(&handle, "note add", &["t2", "D4", "6", "1"]);
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let from = pos2(bar.left() + bar.width() + 2.0, lane_y(&ui, "t1"));
    let to = pos2(bar.left() + 2.0 * bar.width() + 2.0, lane_y(&ui, "t2"));

    // Ctrl+C copies only the [4, 8) slices without modifying the project.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    ui.key_press_modifiers(Modifiers::CTRL, Key::C);
    ui.step();
    assert_eq!(handle.status().undo_depth, base);
    assert_eq!(handle.snapshot().tracks(), before.tracks());

    // Esc clears range, click t3 at bar 5 (beat 16), Ctrl+V pastes both slices with track offset.
    ui.key_press(Key::Escape);
    ui.step();
    let dest = pos2(bar.center().x + 4.0 * bar.width(), lane_y(&ui, "t3"));
    click(&mut ui, dest, PointerButton::Primary, 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::V);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let c_t3 = &project.track("t3").unwrap().clips()[0];
        let c_t4 = &project.track("t4").unwrap().clips()[0];
        assert_eq!(c_t3.start(), Ticks::try_from(16.0).unwrap());
        assert_eq!(c_t3.span(), Ticks::try_from(4.0).unwrap());
        assert_eq!(c_t3.notes().len(), 1);
        assert_eq!(c_t3.notes()[0].start(), Ticks::try_from(17.0).unwrap());
        assert_eq!(c_t4.start(), Ticks::try_from(16.0).unwrap());
        assert_eq!(c_t4.span(), Ticks::try_from(4.0).unwrap());
        assert_eq!(c_t4.notes().len(), 1);
        assert_eq!(c_t4.notes()[0].start(), Ticks::try_from(18.0).unwrap());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.status().undo_depth, base);

    // Ctrl+X copies and removes the [4, 8) slices in one undo step.
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    ui.key_press_modifiers(Modifiers::CTRL, Key::X);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    for track_id in ["t1", "t2"] {
        let clips = handle.snapshot().track(track_id).unwrap().clips().to_vec();
        assert_eq!(clips.len(), 2, "{track_id}");
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
    }
    click(&mut ui, dest, PointerButton::Primary, 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::V);
    ui.step();
    assert_eq!(handle.snapshot().track("t3").unwrap().clips().len(), 1);
    assert_eq!(handle.snapshot().track("t4").unwrap().clips().len(), 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);

    // Ctrl+D duplicates [4, 8) immediately after selection end [8, 12) in one undo step.
    let from1 = pos2(bar.left() + bar.width() + 2.0, lane_y(&ui, "t1"));
    let to1 = pos2(bar.left() + 2.0 * bar.width() + 2.0, lane_y(&ui, "t1"));
    begin_drag(&mut ui, from1, to1);
    release(&mut ui, to1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::D);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].start(), Ticks::ZERO);
        assert_eq!(clips[0].end(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[1].end(), Ticks::try_from(12.0).unwrap());
        assert_eq!(clips[1].notes().len(), 1);
        assert_eq!(clips[1].notes()[0].pitch().midi(), 64);
        assert_eq!(clips[1].notes()[0].start(), Ticks::try_from(9.0).unwrap());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn beat_snapped_body_drag_supports_backspace_and_paste_at_selection_start() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "8"]);
    execute(&handle, "note add", &["t1", "C4", "0.5", "0.5"]);
    execute(&handle, "note add", &["t1", "E4", "3", "1"]);
    execute(&handle, "note add", &["t1", "G4", "6.5", "0.5"]);
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let y = lane_y(&ui, "t1");
    let left = bar_cursor(&ui).left();
    // Zoom in so 1 beat is wide and unambiguous.
    point(&mut ui, pos2(left, y));
    ui.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 12.0),
        modifiers: Modifiers::CTRL,
        source: egui::MouseWheelSource::Wheel,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
    let bar = bar_cursor(&ui);
    let beat_w = bar.width() / 4.0;
    // Ctrl+drag selects beat-snapped [2, 6).
    let from = pos2(bar.left() + 2.0 * beat_w + 1.0, y);
    let to = pos2(bar.left() + 6.0 * beat_w + 1.0, y);
    ui.event(Event::ModifiersChanged(Modifiers::CTRL));
    begin_drag(&mut ui, from, to);
    release(&mut ui, to);
    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    ui.step();

    // Copy [2, 6) then Backspace removes only [2, 6) in one undo step.
    ui.key_press_modifiers(Modifiers::CTRL, Key::C);
    ui.step();
    ui.key_press(Key::Backspace);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].end(), Ticks::try_from(2.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(6.0).unwrap());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());

    // Select [0, 4) and paste the [2, 6) slice at selection start (beat 0) in one undo step.
    let s_from = pos2(bar.left() + 1.0, y);
    let s_to = pos2(bar.left() + bar.width() + 1.0, y);
    begin_drag(&mut ui, s_from, s_to);
    release(&mut ui, s_to);
    ui.key_press_modifiers(Modifiers::CTRL, Key::V);
    ui.step();
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].start(), Ticks::ZERO);
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[0].notes().len(), 1);
        assert_eq!(clips[0].notes()[0].pitch().midi(), 64);
        assert_eq!(clips[0].notes()[0].start(), Ticks::try_from(1.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].end(), Ticks::try_from(8.0).unwrap());
    }
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks(), before.tracks());
}
