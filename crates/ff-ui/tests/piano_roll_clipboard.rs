//! The roll clipboard copies note IDs without editing the session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Context, Event, Key, Modifiers, RawInput, Role};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Note, Ticks};
use ff_engine::{SessionHandle, Status};
use ff_ui::App;
use roll::{execute, focus_roll, frame, notes_painted};

fn phrase(handle: &SessionHandle) {
    execute(handle, "clip add", &["t1", "0", "4"]);
    execute(
        handle,
        "note add",
        &["t1", "C4", "0", "0.25", "--vel", "127"],
    );
    execute(
        handle,
        "note add",
        &["t1", "E4", "0.5", "0.75", "--vel", "110"],
    );
}

fn press(ui: &mut Harness<'_, Option<App>>, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

#[test]
fn copying_in_the_roll_does_not_edit_the_session_or_toggle_the_click() {
    let handle = roll::session();
    phrase(&handle);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("phrase.ffp");
    execute(&handle, "save", &[path.to_str().unwrap()]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    assert_eq!(notes_painted(&ui).count(), 1);
    let base = handle.status();
    assert!(!base.dirty);
    assert!(!base.click);
    press(&mut ui, Modifiers::CTRL, Key::C);
    ui.get_by_label("Select notes first (Ctrl+A selects the clip).");
    assert_eq!(handle.status(), base);

    press(&mut ui, Modifiers::CTRL, Key::A);
    ui.event(Event::Copy);
    ui.step();
    ui.get_by_label("Copied 2 notes.");
    assert_eq!(handle.status(), base);
}

fn raw_key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn native_input(ui: &mut Harness<'_, Option<App>>, events: Vec<Event>) {
    let mut input = RawInput {
        events,
        ..Default::default()
    };
    let app = ui
        .state_mut()
        .as_mut()
        .expect("the first frame built the app");
    eframe::App::raw_input_hook(app, &Context::default(), &mut input);
    ui.input_mut().events = input.events;
    ui.step();
}

fn selected_phrase(handle: &SessionHandle) -> Harness<'static, Option<App>> {
    let mut ui = frame(handle);
    focus_roll(&mut ui);
    press(&mut ui, Modifiers::CTRL, Key::A);
    press(&mut ui, Modifiers::CTRL, Key::C);
    ui.get_by_label("Copied 2 notes.");
    ui
}

fn advance(ui: &mut Harness<'_, Option<App>>, steps: usize) {
    for _ in 0..steps {
        press(ui, Modifiers::NONE, Key::ArrowRight);
    }
}

#[test]
fn paste_keeps_the_phrase_and_one_undo_removes_both_copies() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    let original = handle.snapshot();
    let base = handle.status();
    advance(&mut ui, 4);
    press(&mut ui, Modifiers::NONE, Key::ArrowUp);
    press(&mut ui, Modifiers::CTRL, Key::V);
    ui.get_by_label("Pasted 2 notes.");
    let pasted = handle.snapshot();
    let notes = pasted.tracks()[0].clips()[0].notes();
    assert_eq!(notes.len(), 4);
    for ((source, copy), id) in notes[..2].iter().zip(&notes[2..]).zip(["n3", "n4"]) {
        assert_eq!(copy.id(), id);
        assert_eq!(
            copy.start(),
            Ticks::try_from(source.start().beats() + 1.0).unwrap()
        );
        assert_eq!(copy.pitch(), source.pitch());
        assert_eq!(copy.length(), source.length());
        assert_eq!(copy.vel(), source.vel());
    }
    assert_eq!(
        handle.status(),
        Status {
            revision: base.revision + 1,
            undo_depth: base.undo_depth + 1,
            ..base
        }
    );
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot(), original);
}

#[test]
fn each_paste_copies_the_same_sources_and_selects_only_the_new_notes() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    advance(&mut ui, 4);
    ui.event(Event::Paste("not part of the phrase".into()));
    ui.step();
    advance(&mut ui, 4);
    press(&mut ui, Modifiers::CTRL, Key::V);
    press(&mut ui, Modifiers::SHIFT, Key::ArrowUp);

    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].clips()[0].notes();
    assert_eq!(
        notes.iter().map(Note::id).collect::<Vec<_>>(),
        ["n1", "n2", "n3", "n4", "n5", "n6"]
    );
    assert_eq!(
        notes.iter().map(Note::start).collect::<Vec<_>>(),
        [0.0, 0.5, 1.0, 1.5, 2.0, 2.5].map(|beat| Ticks::try_from(beat).unwrap())
    );
    assert_eq!(
        notes
            .iter()
            .map(|note| note.pitch().midi())
            .collect::<Vec<_>>(),
        [60, 64, 60, 64, 61, 65]
    );
}

#[test]
fn paste_skips_deleted_notes_and_does_nothing_when_all_sources_are_gone() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    execute(&handle, "note remove", &["n1"]);
    advance(&mut ui, 4);
    press(&mut ui, Modifiers::CTRL, Key::V);
    ui.get_by_label("Pasted 1 note.");
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].clips()[0].notes();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1].start(), Ticks::try_from(1.0).unwrap());
    assert_eq!(notes[1].pitch(), notes[0].pitch());

    execute(&handle, "note remove", &["n2"]);
    let base = handle.status();
    press(&mut ui, Modifiers::CTRL, Key::V);
    ui.get_by_label("Nothing to paste.");
    assert_eq!(handle.status(), base);
}

#[test]
fn opening_a_project_from_another_client_invalidates_the_copied_ids() {
    let a = roll::session();
    phrase(&a);
    let b = roll::session();
    execute(&b, "clip add", &["t1", "0", "4"]);
    execute(&b, "note add", &["t1", "G4", "0", "0.25"]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.ffp");
    execute(&b, "save", &[path.to_str().unwrap()]);
    let mut ui = selected_phrase(&a);

    execute(&a, "open", &[path.to_str().unwrap(), "--discard"]);
    let base = a.status();
    native_input(&mut ui, vec![raw_key(Key::V, Modifiers::CTRL)]);
    assert_eq!(a.status(), base);
    ui.get_by_label("Nothing to paste.");

    native_input(
        &mut ui,
        vec![
            raw_key(Key::A, Modifiers::CTRL),
            Event::Copy,
            raw_key(Key::V, Modifiers::CTRL),
        ],
    );
    ui.get_by_label("Pasted 1 note.");
    let snapshot = a.snapshot();
    let notes = snapshot.tracks()[0].clips()[0].notes();
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|note| note.pitch().midi() == 67));
}

#[test]
fn undo_then_add_does_not_replace_a_copied_source() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    execute(&handle, "undo", &[]);
    execute(&handle, "note add", &["t1", "G4", "0.5", "0.25"]);
    execute(&handle, "note set", &["n1", "--pitch", "D4"]);
    advance(&mut ui, 4);
    native_input(&mut ui, vec![raw_key(Key::V, Modifiers::CTRL)]);
    ui.get_by_label("Pasted 1 note.");
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].clips()[0].notes();
    assert_eq!(
        notes.iter().map(Note::id).collect::<Vec<_>>(),
        ["n1", "n3", "n4"]
    );
    assert_eq!(notes[2].pitch().midi(), 62);
}

#[test]
fn paste_rejects_a_phrase_that_would_start_notes_in_a_clip_repeat() {
    let handle = roll::session();
    phrase(&handle);
    execute(&handle, "clip loop", &["c1", "3"]);
    let mut ui = selected_phrase(&handle);
    let original = handle.snapshot();
    let base = handle.status();
    advance(&mut ui, 15);
    press(&mut ui, Modifiers::CTRL, Key::V);
    ui.get_by_label_contains("copy of note n2 cannot start at beat 4.25");
    assert_eq!(handle.status(), base);
    assert_eq!(handle.snapshot(), original);
}

#[test]
fn paste_into_another_tracks_clip_uses_the_roll_clipboard() {
    let handle = roll::session();
    phrase(&handle);
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t2", "0", "4"]);
    let mut ui = selected_phrase(&handle);
    for key in [Key::Escape, Key::ArrowDown, Key::Enter] {
        press(&mut ui, Modifiers::NONE, key);
    }
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Modifiers::CTRL, Key::C);
    ui.get_by_label("Select notes first (Ctrl+A selects the clip).");
    press(&mut ui, Modifiers::CTRL, Key::V);
    ui.get_by_label("Pasted 2 notes.");
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.tracks()[0].clips()[0].notes().len(), 2);
    let dest = &snapshot.tracks()[1].clips()[0];
    assert_eq!(dest.id(), "c2");
    assert_eq!(
        dest.notes().iter().map(Note::id).collect::<Vec<_>>(),
        ["n3", "n4"]
    );
}

#[test]
fn the_open_prompt_requests_and_receives_text_paste_instead_of_pasting_notes() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    press(&mut ui, Modifiers::NONE, Key::Colon);
    let base = handle.status();
    // A queued key release would overwrite the frame's viewport output.
    ui.event(Event::Key {
        key: Key::V,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    ui.step();
    assert!(
        ui.output().viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::RequestPaste)
    );
    ui.event(Event::Paste("tempo set 102".into()));
    ui.step();
    ui.get(By::new().role(Role::TextInput).value("tempo set 102"));
    assert_eq!(handle.status(), base);
}
