//! Pointer gestures preview locally and commit to the shared session on release.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Shape,
    TouchPhase, pos2, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, focus_roll, frame, notes_painted, session};

type RollFrame = Harness<'static, Option<App>>;

fn button(ui: &mut RollFrame, pos: Pos2, button: PointerButton, pressed: bool) {
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

fn point(ui: &mut RollFrame, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn drag(ui: &mut RollFrame, from: Pos2, to: Pos2) {
    point(ui, from);
    button(ui, from, PointerButton::Primary, true);
    point(ui, to);
}

#[test]
fn body_drag_previews_then_commits_and_escape_or_return_to_origin_cancel() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "127"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let original = notes_painted(&ui).next().unwrap();
    let from = original.center();
    let to = from + vec2(original.width(), -original.height());
    let base = handle.status();
    drag(&mut ui, from, to);
    assert_eq!(handle.status().revision, base.revision);
    let preview = notes_painted(&ui).next().unwrap();
    assert!(preview.center().distance(to) < 0.01);
    ui.key_press(Key::Escape);
    ui.step();
    assert_eq!(notes_painted(&ui).next(), Some(original));
    button(&mut ui, to, PointerButton::Primary, false);
    assert_eq!(handle.status().revision, base.revision);

    drag(&mut ui, from, to);
    point(&mut ui, from);
    button(&mut ui, from, PointerButton::Primary, false);
    assert_eq!(handle.status().revision, base.revision);

    drag(&mut ui, from, to);
    button(&mut ui, to, PointerButton::Primary, false);
    let snapshot = handle.snapshot();
    let note = &snapshot.tracks()[0].notes()[0];
    assert_eq!(note.pitch().midi(), 61);
    assert!((note.start().beats() - 1.5).abs() < f64::EPSILON);
    assert!((note.length().beats() - 0.5).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base.undo_depth + 1);
}

#[test]
fn edge_drag_resizes_and_box_drag_selects_only_enclosed_notes() {
    let handle = session();
    for (pitch, beat) in [("C4", "1"), ("D4", "2"), ("E4", "4")] {
        execute(
            &handle,
            "note add",
            &["t1", pitch, beat, "0.5", "--vel", "127"],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status().undo_depth;
    let first = notes_painted(&ui).next().unwrap();
    let from = pos2(first.right() - 3.0, first.center().y);
    let to = from + vec2(first.width() / 2.0, first.height() * 2.0);
    drag(&mut ui, from, to);
    button(&mut ui, to, PointerButton::Primary, false);
    let snapshot = handle.snapshot();
    let note = &snapshot.tracks()[0].notes()[0];
    assert_eq!(note.pitch().midi(), 60);
    assert!((note.start().beats() - 1.0).abs() < f64::EPSILON);
    assert!((note.length().beats() - 0.75).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base + 1);

    ui.step();
    let notes = notes_painted(&ui).collect::<Vec<_>>();
    let from = notes[0].left_bottom() + vec2(-5.0, 3.0);
    let to = notes[1].right_top() + vec2(5.0, -3.0);
    drag(&mut ui, from, to);
    button(&mut ui, to, PointerButton::Primary, false);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    let snapshot = handle.snapshot();
    for (note, expected) in snapshot.tracks()[0].notes().iter().zip([1.25, 2.25, 4.0]) {
        assert!((note.start().beats() - expected).abs() < f64::EPSILON);
    }
    assert_eq!(handle.status().undo_depth, base + 2);
}

#[test]
fn double_click_still_draws_on_an_unmapped_kit_key() {
    let handle = session();
    execute(&handle, "kit new", &["key-rack"]);
    execute(&handle, "kit pad set", &["key-rack", "C4", "init"]);
    execute(&handle, "track patch", &["t1", "key-rack"]);
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "127"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let first = notes_painted(&ui).next().unwrap();
    let pos = first.left_center() + vec2(2.375 * first.width(), first.height());
    point(&mut ui, pos);
    for _ in 0..2 {
        button(&mut ui, pos, PointerButton::Primary, true);
        button(&mut ui, pos, PointerButton::Primary, false);
    }
    ui.step();
    ui.get_by_label_contains("No pad at B3");
    let snapshot = handle.snapshot();
    let note = &snapshot.tracks()[0].notes()[1];
    assert_eq!(note.pitch().midi(), 59);
    assert!((note.start().beats() - 2.0).abs() < f64::EPSILON);
}

#[test]
fn double_click_adds_in_the_clicked_cell_and_right_click_removes() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "127"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status().undo_depth;
    let first = notes_painted(&ui).next().unwrap();
    // Beat 2.1875 is in the right half of the cell that starts at beat 2.
    let pos = first.left_center() + vec2(2.375 * first.width(), first.height());
    point(&mut ui, pos);
    for _ in 0..2 {
        button(&mut ui, pos, PointerButton::Primary, true);
        button(&mut ui, pos, PointerButton::Primary, false);
    }
    let snapshot = handle.snapshot();
    let second = &snapshot.tracks()[0].notes()[1];
    assert_eq!(second.pitch().midi(), 59);
    assert!((second.start().beats() - 2.0).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base + 1);
    button(&mut ui, pos, PointerButton::Secondary, true);
    button(&mut ui, pos, PointerButton::Secondary, false);
    assert_eq!(handle.snapshot().tracks()[0].notes().len(), 1);
    assert_eq!(handle.status().undo_depth, base + 2);
}

#[test]
fn ruler_drags_set_and_enable_the_loop_in_one_undo_step() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "1", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status();
    let note = notes_painted(&ui).next().unwrap();
    let roll = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == egui::Color32::TRANSPARENT
                    && rect.stroke.color == Palette::default().accent()
                    && rect.rect.contains_rect(note) =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .unwrap();
    let from = pos2(note.left() + 3.0 * note.width(), roll.top() + 8.0);
    let to = from + vec2(4.0 * note.width(), 0.0);
    drag(&mut ui, from, to);
    assert_eq!(handle.status().revision, base.revision);
    button(&mut ui, to, PointerButton::Primary, false);
    let status = handle.status();
    assert_eq!(status.undo_depth, base.undo_depth + 1);
    assert!(status.transport.loop_region.on);
    assert!((status.transport.loop_region.start - 4.0).abs() < f64::EPSILON);
    assert!((status.transport.loop_region.end - 8.0).abs() < f64::EPSILON);
    execute(&handle, "undo", &[]);
    assert_eq!(
        handle.status().transport.loop_region,
        base.transport.loop_region
    );
    point(&mut ui, from);
    button(&mut ui, from, PointerButton::Primary, true);
    button(&mut ui, from, PointerButton::Primary, false);
    assert!((handle.status().transport.position - 4.0).abs() < f64::EPSILON);
}

#[test]
fn wheel_pans_and_zooms_without_changing_the_track() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let before = handle.snapshot();
    let original = notes_painted(&ui).next().unwrap();
    point(&mut ui, original.left_center());
    let mut scroll = |unit, delta, modifiers| {
        ui.event(Event::MouseWheel {
            unit,
            delta: vec2(0.0, delta),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers,
        });
        ui.step();
        notes_painted(&ui).next().expect("the note stays in view")
    };
    let vertical = scroll(MouseWheelUnit::Line, 1.0, Modifiers::NONE);
    assert!((vertical.width() - original.width()).abs() < 0.01);
    assert!((vertical.top() - original.top() - original.height()).abs() < 0.01);
    let zoomed = scroll(MouseWheelUnit::Line, 1.0, Modifiers::CTRL);
    assert!((zoomed.left() - original.left()).abs() < 0.01);
    assert!(zoomed.width() > original.width());
    let panned = scroll(MouseWheelUnit::Line, -1.0, Modifiers::SHIFT);
    assert!(panned.left() < zoomed.left());
    assert!((panned.width() - zoomed.width()).abs() < 0.01);
    assert!((panned.top() - zoomed.top()).abs() < 0.01);
    let zoomed_out = scroll(MouseWheelUnit::Point, -20.0, Modifiers::CTRL);
    assert!(zoomed_out.width() < panned.width());
    assert!((zoomed_out.top() - panned.top()).abs() < 0.01);
    assert_eq!(handle.snapshot(), before);
}

#[test]
fn alt_wheel_resizes_the_pitch_rows_without_changing_time() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let before = handle.snapshot();
    let original = notes_painted(&ui).next().unwrap();
    point(&mut ui, original.center());
    let mut scroll = |delta| {
        ui.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, delta),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::ALT,
        });
        ui.run_steps(2);
        notes_painted(&ui).next().expect("the note stays in view")
    };
    let taller = scroll(1.0);
    assert!(taller.height() > original.height());
    assert!((taller.left() - original.left()).abs() < 0.01);
    assert!((taller.width() - original.width()).abs() < 0.01);
    let shorter = scroll(-2.0);
    assert!(shorter.height() < original.height());
    assert_eq!(handle.snapshot(), before);
}
