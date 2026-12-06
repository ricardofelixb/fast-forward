//! Timing shortcuts edit the roll selection through the live session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_engine::{SessionHandle, Status};
use ff_ui::App;
use roll::{execute, focus_roll, frame, notes_painted};

fn press(ui: &mut Harness<'_, Option<App>>, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn starts(handle: &SessionHandle) -> Vec<Ticks> {
    handle.snapshot().tracks()[0]
        .notes()
        .iter()
        .map(|note| note.start())
        .collect()
}

fn ticks(count: i32) -> Ticks {
    Ticks::try_from(f64::from(count) / 960.0).expect("fixture time fits")
}

#[test]
fn quantize_updates_both_selected_notes_in_one_undo_step() {
    let handle = roll::session();
    for (pitch, start) in [("C4", "0.13"), ("D4", "0.4")] {
        execute(&handle, "note add", &["t1", pitch, start, "0.25"]);
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    let original = handle.snapshot();
    let base = handle.status();

    press(&mut ui, Modifiers::CTRL, Key::U);
    assert_eq!(starts(&handle), [240, 480].map(ticks));
    assert_eq!(
        handle.status(),
        Status {
            revision: base.revision + 1,
            undo_depth: base.undo_depth + 1,
            ..base
        }
    );
    assert!(!handle.is_quitting());
    ui.get_by_label("Quantized 2 notes to 1/4 beat.");
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot(), original);

    press(&mut ui, Modifiers::NONE, Key::Period);
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].notes();
    assert_eq!(
        notes.iter().map(|note| note.id()).collect::<Vec<_>>(),
        ["n1", "n2"]
    );
    assert!(notes.iter().all(|note| note.vel() == 110));
}

#[test]
fn quantize_uses_the_coarser_grid_after_bracket() {
    let handle = roll::session();
    execute(&handle, "note add", &["t1", "C4", "0.32", "0.25"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    press(&mut ui, Modifiers::NONE, Key::CloseBracket);
    press(&mut ui, Modifiers::CTRL, Key::U);
    assert_eq!(starts(&handle), [320].map(ticks));
    ui.get_by_label("Quantized 1 note to 1/3 beat.");
}

#[test]
fn quantize_without_a_selection_leaves_the_clip_alone() {
    let handle = roll::session();
    execute(&handle, "note add", &["t1", "C4", "0.13", "0.25"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status();
    press(&mut ui, Modifiers::CTRL, Key::U);
    assert_eq!(handle.status(), base);
    ui.get_by_label("Select notes first (Ctrl+A selects the clip).");
}

#[test]
fn timing_shortcuts_do_nothing_during_a_drag() {
    let handle = roll::session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1.13", "0.5", "--vel", "127"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    let original = notes_painted(&ui).next().unwrap();
    let from = original.center();
    ui.event(Event::PointerMoved(from));
    ui.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    let to = from + vec2(original.width(), 0.0);
    ui.event(Event::PointerMoved(to));
    ui.step();
    assert_ne!(notes_painted(&ui).next(), Some(original));

    let base = handle.status();
    press(&mut ui, Modifiers::CTRL, Key::U);
    assert_eq!(handle.status(), base);
    press(&mut ui, Modifiers::NONE, Key::G);
    assert_eq!(handle.status(), base);

    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    assert_eq!(handle.status(), base);
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get_by_label("Swing 10% on 1/4 beat.");
}

#[test]
fn quantize_keeps_a_note_in_the_first_pass_of_a_repeated_clip() {
    let handle = roll::session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c1", "3"]);
    execute(&handle, "note add", &["t1", "C4", "3.95", "0.25"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    press(&mut ui, Modifiers::CTRL, Key::U);
    let snapshot = handle.snapshot();
    let clip = &snapshot.tracks()[0].clips()[0];
    assert_eq!(clip.notes()[0].start(), ticks(3600));
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(clip.loops(), 3);
}

#[test]
fn swing_steps_delay_odd_grid_lines_and_each_step_is_undoable() {
    let handle = roll::session();
    for step in 0..8 {
        let start = (f64::from(step) / 4.0).to_string();
        execute(&handle, "note add", &["t1", "C4", &start, "0.25"]);
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    let original = starts(&handle);
    let undo_depth = handle.status().undo_depth;

    for _ in 0..3 {
        press(&mut ui, Modifiers::NONE, Key::G);
    }
    assert_eq!(
        starts(&handle),
        [0, 264, 480, 744, 960, 1224, 1440, 1704].map(ticks)
    );
    assert_eq!(handle.status().undo_depth, undo_depth + 3);
    ui.get_by_label("Swing 30% on 1/4 beat.");

    for _ in 0..3 {
        press(&mut ui, Modifiers::SHIFT, Key::G);
    }
    assert_eq!(starts(&handle), original);
    assert_eq!(handle.status().undo_depth, undo_depth + 6);
    ui.get_by_label("Swing 0% on 1/4 beat.");
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(
        starts(&handle),
        [0, 248, 480, 728, 960, 1208, 1440, 1688].map(ticks)
    );
}

#[test]
fn swing_at_either_limit_still_applies_the_command() {
    let handle = roll::session();
    execute(&handle, "note add", &["t1", "C4", "0.25", "0.25"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    let undo_depth = handle.status().undo_depth;

    press(&mut ui, Modifiers::SHIFT, Key::G);
    ui.get_by_label("Swing 0% on 1/4 beat.");
    assert_eq!(handle.status().undo_depth, undo_depth + 1);
    assert_eq!(starts(&handle), [240].map(ticks));

    for _ in 0..11 {
        press(&mut ui, Modifiers::NONE, Key::G);
    }
    ui.get_by_label("Swing 100% on 1/4 beat.");
    assert_eq!(handle.status().undo_depth, undo_depth + 12);
    assert_eq!(starts(&handle), [320].map(ticks));
    press(&mut ui, Modifiers::SHIFT, Key::G);
    ui.get_by_label("Swing 90% on 1/4 beat.");
    assert_eq!(starts(&handle), [312].map(ticks));
}

#[test]
fn swing_changes_amount_only_with_a_selection_and_uses_the_current_grid() {
    let handle = roll::session();
    execute(&handle, "note add", &["t1", "C4", "0.33", "0.25"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status();
    press(&mut ui, Modifiers::NONE, Key::G);
    assert_eq!(handle.status(), base);
    ui.get_by_label("Select notes first (Ctrl+A selects the clip).");

    press(&mut ui, Modifiers::CTRL, Key::A);
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get_by_label("Swing 10% on 1/4 beat.");
    assert_eq!(starts(&handle), [248].map(ticks));

    execute(&handle, "note add", &["t1", "C4", "0.64", "0.25"]);
    press(&mut ui, Modifiers::CTRL, Key::A);
    press(&mut ui, Modifiers::NONE, Key::CloseBracket);
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get_by_label("Swing 20% on 1/3 beat.");
    assert_eq!(starts(&handle), [341, 640].map(ticks));
}
