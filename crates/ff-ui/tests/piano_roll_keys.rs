//! Piano roll shortcuts commit through the live session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Context, Event, Key, Modifiers, RawInput, Shape, Stroke};
use egui_kittest::kittest::Queryable;
use ff_ui::{App, Palette, UiOptions};
use roll::{execute, focus_roll, frame, notes_painted, session};

#[test]
fn add_move_resize_change_velocity_and_delete_are_separate_undo_steps() {
    let handle = session();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let base = handle.status().undo_depth;
    ui.key_press(Key::Enter);
    ui.step();
    let snapshot = handle.snapshot();
    let original = &snapshot.tracks()[0].notes()[0];
    assert_eq!(original.pitch().midi(), 60);
    assert!(original.start().beats().abs() < f64::EPSILON);
    assert!((original.length().beats() - 0.25).abs() < f64::EPSILON);
    assert_eq!(original.vel(), 100);
    assert_eq!(handle.status().undo_depth, base + 1);

    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    ui.step();
    assert_eq!(handle.snapshot().tracks()[0].notes()[0].pitch().midi(), 61);
    assert_eq!(handle.snapshot().tracks()[0].notes()[0].id(), original.id());
    assert_eq!(handle.status().undo_depth, base + 2);

    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    ui.step();
    assert!((handle.snapshot().tracks()[0].notes()[0].length().beats() - 0.5).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base + 3);

    ui.key_press(Key::Period);
    ui.step();
    assert_eq!(handle.snapshot().tracks()[0].notes()[0].vel(), 110);
    assert_eq!(handle.status().undo_depth, base + 4);

    ui.key_press(Key::Delete);
    ui.step();
    assert_eq!(
        handle.snapshot().tracks()[0].notes(),
        Vec::<&ff_core::Note>::new()
    );
    assert_eq!(handle.status().undo_depth, base + 5);
    for _ in 0..4 {
        execute(&handle, "undo", &[]);
    }
    assert_eq!(
        handle.snapshot().tracks()[0].notes(),
        std::slice::from_ref(original)
    );
}

#[test]
fn group_moves_are_atomic_and_removed_ids_leave_the_selection() {
    let handle = session();
    for pitch in ["C4", "D4", "E4"] {
        execute(
            &handle,
            "note add",
            &["t1", pitch, "0", "0.25", "--vel", "117"],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.step();
    let base = handle.status();
    let before = handle.snapshot();
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    ui.step();
    assert_eq!(handle.status().revision, base.revision);
    assert_eq!(handle.snapshot(), before);

    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(handle.status().undo_depth, base.undo_depth + 1);
    assert!(
        handle.snapshot().tracks()[0]
            .notes()
            .iter()
            .all(|n| (n.start().beats() - 0.25).abs() < f64::EPSILON)
    );
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot(), before);

    execute(&handle.clone(), "note remove", &["n2"]);
    ui.key_press(Key::Period);
    ui.step();
    assert!(
        handle.snapshot().tracks()[0]
            .notes()
            .iter()
            .all(|n| n.vel() == 127)
    );
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 2);
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    ui.step();
    ui.get_by_label_contains("length");
    assert!(
        handle.snapshot().tracks()[0]
            .notes()
            .iter()
            .all(|n| (n.length().beats() - 0.25).abs() < f64::EPSILON)
    );
}

#[test]
fn snap_to_scale_fixes_selected_notes_in_one_undo_step_and_selects_the_fixed_ids() {
    let handle = session();
    execute(&handle, "scale set", &["D", "minor"]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t1", "4", "4"]);
    for (pitch, start) in [("D#4", "0.5"), ("F4", "1.5"), ("C#4", "4.5")] {
        execute(
            &handle,
            "note add",
            &["t1", pitch, start, "0.5", "--vel", "127"],
        );
    }
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.step();
    ui.key_press_modifiers(Modifiers::CTRL, Key::K);
    ui.step();
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].notes();
    assert_eq!(notes[0].id(), "n1");
    assert_eq!(notes[0].pitch().midi(), 62);
    assert_eq!(notes[1..], before.tracks()[0].notes()[1..]);
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.step();
    let selected = Stroke::new(1.0, Palette::default().visuals().text_color());
    let [fixed, kept]: [_; 2] = notes_painted(&ui).collect::<Vec<_>>().try_into().unwrap();
    let is_selected = |note| {
        ui.output().shapes.iter().any(|clip| {
            matches!(&clip.shape, Shape::Rect(rect) if rect.rect == note && rect.stroke == selected)
        })
    };
    assert!(is_selected(fixed));
    assert!(!is_selected(kept));

    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn snap_to_scale_without_selection_fixes_the_track_and_reports_refusals() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t1", "4", "4"]);
    for start in ["0.5", "4.5"] {
        execute(&handle, "note add", &["t1", "D#4", start, "0.5"]);
    }
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::K);
    ui.step();
    ui.get_by_label_contains("The song has no scale.");
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, depth);

    execute(&handle, "scale set", &["D", "minor"]);
    ui.key_press_modifiers(Modifiers::CTRL, Key::K);
    ui.step();
    let snapped = handle.snapshot();
    let depth = handle.status().undo_depth;
    assert!(
        snapped.tracks()[0]
            .notes()
            .iter()
            .all(|note| note.pitch().midi() == 62)
    );

    ui.key_press_modifiers(Modifiers::CTRL, Key::K);
    ui.step();
    ui.get_by_label_contains("No off-scale notes on t1.");
    assert_eq!(handle.snapshot(), snapped);
    assert_eq!(handle.status().undo_depth, depth);

    execute(&handle, "kit new", &["key-rack"]);
    execute(&handle, "track patch", &["t1", "key-rack"]);
    let kit = handle.snapshot();
    let depth = handle.status().undo_depth;
    ui.key_press_modifiers(Modifiers::CTRL, Key::K);
    ui.step();
    ui.get_by_label_contains("t1 is a kit track.");
    assert_eq!(handle.snapshot(), kit);
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn cursor_shortcuts_seek_set_loop_and_reuse_the_last_length() {
    let handle = session();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press(Key::PageUp);
    ui.key_press(Key::CloseBracket);
    ui.key_press(Key::CloseBracket);
    ui.key_press(Key::ArrowRight);
    ui.key_press(Key::Enter);
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    ui.key_press(Key::PageDown);
    ui.key_press(Key::ArrowRight);
    ui.key_press(Key::P);
    ui.step();
    let position = handle.status().transport.position;
    assert!((position - 1.0).abs() < f64::EPSILON);
    ui.key_press(Key::Enter);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::L);
    ui.step();
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].notes();
    assert_eq!(
        notes
            .iter()
            .map(|note| note.pitch().midi())
            .collect::<Vec<_>>(),
        [72, 60]
    );
    assert_eq!(notes[0].length(), notes[1].length());
    assert!(notes[0].length().beats() > 0.5);
    let region = handle.status().transport.loop_region;
    assert!((region.start - 0.5).abs() < f64::EPSILON);
    assert!((region.end - 1.0 - notes[1].length().beats()).abs() < f64::EPSILON);
}

#[test]
fn each_roll_key_in_one_frame_uses_the_previous_keys_result() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let ctx = Context::default();
    let mut app = App::new(
        &ctx,
        handle.clone(),
        UiOptions {
            parse_line: |_| anyhow::bail!("unexpected prompt"),
            controller: None,
        },
    );
    let mut run = |keys: &[Key]| {
        let events = keys
            .iter()
            .flat_map(|key| {
                [true, false].map(|pressed| Event::Key {
                    key: *key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
            })
            .collect();
        let output = ctx.run_ui(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ui| app.show(ui),
        );
        output.drop_without_applying_deltas();
    };
    run(&[]);
    run(&[Key::Tab]);
    run(&[Key::Enter]);
    let depth = handle.status().undo_depth;
    run(&[Key::Enter, Key::Enter, Key::ArrowRight, Key::Enter]);
    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].notes().len(), 2);
    assert!((project.tracks()[0].notes()[1].start().beats() - 0.25).abs() < f64::EPSILON);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.status().undo_depth, depth + 2);
}
