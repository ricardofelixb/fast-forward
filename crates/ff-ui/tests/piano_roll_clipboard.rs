//! The roll clipboard copies note IDs without editing the session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Event, Key, Modifiers, PointerButton, RawInput, Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Command, Note, Ticks};
use ff_engine::{SessionHandle, Status};
use ff_ui::{App, UiOptions};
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
    let ctx = ui.ctx.clone();
    let mut input = RawInput {
        events,
        ..Default::default()
    };
    let app = ui
        .state_mut()
        .as_mut()
        .expect("the first frame built the app");
    eframe::App::raw_input_hook(app, &ctx, &mut input);
    ui.input_mut().events = input.events;
    ui.step();
    let mut output = ui.output().clone();
    let app = ui
        .state_mut()
        .as_mut()
        .expect("the first frame built the app");
    eframe::App::output_hook(app, &ctx, &mut output);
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
fn a_native_paste_event_copies_notes_without_double_pasting_with_the_key() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    advance(&mut ui, 4);
    native_input(&mut ui, vec![Event::Paste("irrelevant text".into())]);
    assert_eq!(handle.snapshot().tracks()[0].clips()[0].notes().len(), 4);
    advance(&mut ui, 4);
    native_input(
        &mut ui,
        vec![
            raw_key(Key::V, Modifiers::CTRL),
            Event::Paste("same shortcut".into()),
        ],
    );
    assert_eq!(handle.snapshot().tracks()[0].clips()[0].notes().len(), 6);
}

#[test]
fn the_open_prompt_receives_text_paste_instead_of_pasting_notes() {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    press(&mut ui, Modifiers::NONE, Key::Colon);
    let base = handle.status();
    native_input(&mut ui, vec![Event::Paste("tempo set 102".into())]);
    ui.get(By::new().role(Role::TextInput).value("tempo set 102"));
    assert_eq!(handle.status(), base);
}

#[test]
fn copy_from_settings_pastes_into_the_prompt_even_when_the_roll_is_open() {
    settings_text_pastes_into_the_prompt(Key::C);
}

#[test]
fn cut_from_settings_pastes_into_the_prompt_even_when_the_roll_is_open() {
    settings_text_pastes_into_the_prompt(Key::X);
}

fn settings_text_pastes_into_the_prompt(shortcut: Key) {
    let handle = roll::session();
    phrase(&handle);
    let mut ui = selected_phrase(&handle);
    native_input(&mut ui, vec![raw_key(Key::Comma, Modifiers::CTRL)]);
    ui.run();
    let heading = ui.get_by_label("Settings").rect();
    let start = heading.left_center() + vec2(1.0, 0.0);
    let end = heading.right_center() - vec2(1.0, 0.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    native_input(
        &mut ui,
        vec![Event::PointerMoved(start), button(start, true)],
    );
    native_input(&mut ui, vec![Event::PointerMoved(end)]);
    native_input(&mut ui, vec![button(end, false)]);
    native_input(&mut ui, vec![raw_key(shortcut, Modifiers::COMMAND)]);
    native_input(&mut ui, vec![raw_key(Key::Escape, Modifiers::NONE)]);
    native_input(&mut ui, vec![raw_key(Key::Colon, Modifiers::NONE)]);
    native_input(
        &mut ui,
        vec![
            Event::Text("track add CHECK".into()),
            raw_key(Key::V, Modifiers::COMMAND),
        ],
    );
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("track add CHECKSettings"),
    );
}

#[test]
fn prompt_applies_copy_and_paste_before_submitting_the_command() {
    let handle = roll::session();
    let app_handle = handle.clone();
    let mut ui = Harness::builder().build_ui_state(
        move |ui, app: &mut Option<App>| {
            app.get_or_insert_with(|| {
                App::new(
                    ui.ctx(),
                    app_handle.clone(),
                    UiOptions {
                        controller: None,
                        parse_line: |line| {
                            let args: Vec<_> = line.split_whitespace().collect();
                            Ok(Command::parse_text("tempo set", &args[2..])?.into())
                        },
                    },
                )
            })
            .show(ui);
        },
        None,
    );
    native_input(&mut ui, vec![raw_key(Key::Colon, Modifiers::NONE)]);
    native_input(&mut ui, vec![Event::Text("2".into())]);
    native_input(&mut ui, vec![raw_key(Key::A, Modifiers::COMMAND)]);
    native_input(&mut ui, vec![raw_key(Key::C, Modifiers::COMMAND)]);
    assert!(
        ui.output()
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "2"))
    );
    native_input(&mut ui, vec![Event::Text("tempo set 30".into())]);
    native_input(
        &mut ui,
        vec![
            raw_key(Key::V, Modifiers::COMMAND),
            raw_key(Key::Enter, Modifiers::NONE),
        ],
    );
    assert_eq!(handle.snapshot().tempo().to_bits(), 302.0_f64.to_bits());
}
