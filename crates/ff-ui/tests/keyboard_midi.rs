//! Play and record from the same key events the window receives.
#![forbid(unsafe_code)]

use std::{
    thread,
    time::{Duration, Instant},
};

use egui::{Event, Key, Modifiers, ViewportEvent, ViewportId, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Command;
use ff_engine::{Session, SessionHandle, audio::AudioOptions};
use ff_ui::{App, UiOptions};

fn command(session: &SessionHandle, name: &str, args: &[&str]) {
    session
        .execute(
            Command::parse_text(name, args)
                .expect("valid test command")
                .into(),
        )
        .result
        .expect("command succeeds");
}

fn window() -> (SessionHandle, Harness<'static>) {
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("silent session");
    command(&session, "track add", &["First"]);
    command(&session, "track add", &["Second"]);
    let mut app = None;
    let handle = session.clone();
    let ui = Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .build_ui(move |ui| {
            app.get_or_insert_with(|| {
                App::new(
                    ui.ctx(),
                    handle.clone(),
                    UiOptions {
                        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                        controller: None,
                    },
                )
            })
            .show(ui);
        });
    (session, ui)
}

#[test]
fn keyboard_mode_takes_precedence_over_letter_shortcuts() {
    let (session, mut ui) = window();
    assert!(ui.query_by_label_contains("KEYS C").is_none());
    ui.key_press_modifiers(Modifiers::SHIFT, Key::M);
    ui.step();
    assert!(ui.get_by_label("KEYS C3").rect().bottom() < 40.0);

    for key in [Key::A, Key::M, Key::J, Key::S, Key::T] {
        ui.key_press(key);
        ui.step();
    }
    assert_eq!(session.status().armed.as_deref(), Some("t1"));
    assert_eq!(session.snapshot().tracks().len(), 2);
    assert!(!session.snapshot().tracks()[0].muted());
    assert!(!session.snapshot().tracks()[0].soloed());

    ui.key_press(Key::Z);
    ui.step();
    ui.get_by_label("KEYS C2");
    ui.key_press(Key::X);
    ui.step();
    ui.get_by_label("KEYS C3");
    assert!(ui.query_by_label("Mixer").is_none());
    for (modifiers, count) in [
        (Modifiers::CTRL, 1),
        (Modifiers::CTRL | Modifiers::SHIFT, 2),
    ] {
        ui.key_press_modifiers(modifiers, Key::Z);
        ui.step();
        assert_eq!(session.snapshot().tracks().len(), count);
    }
    ui.key_press(Key::ArrowDown);
    ui.step();
    assert_eq!(session.status().armed.as_deref(), Some("t2"));
    ui.key_press(Key::Space);
    ui.step();
    assert!(session.status().transport.playing);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::M);
    ui.step();
    assert!(ui.query_by_label("KEYS C3").is_none());
    ui.key_press(Key::M);
    ui.step();
    assert!(session.snapshot().tracks()[1].muted());
}

#[test]
fn note_keys_cannot_answer_the_unsaved_changes_prompt() {
    let (session, mut ui) = window();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    command(&session, "save", &[path.to_str().unwrap()]);
    command(&session, "track rename", &["t1", "Lead"]);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::M);
    ui.step();
    ui.get_by_label("KEYS C3");
    assert!(session.status().dirty);

    let close = |ui: &mut Harness<'_>| {
        ui.input_mut()
            .viewports
            .get_mut(&ViewportId::ROOT)
            .expect("root viewport exists")
            .events
            .push(ViewportEvent::Close);
        ui.step();
        ui.get_by_label("Unsaved changes:");
    };
    close(&mut ui);
    for key in [Key::D, Key::S] {
        ui.key_press(key);
        ui.step();
        assert!(!session.is_quitting(), "{key:?} answered the prompt");
        assert!(session.status().dirty);
        ui.get_by_label("Unsaved changes:");
    }

    ui.key_press(Key::Escape);
    ui.step();
    assert!(ui.query_by_label("Unsaved changes:").is_none());
    assert!(!session.is_quitting());
    assert!(session.status().dirty);

    close(&mut ui);
    ui.get_by_label("Discard").click();
    ui.run_steps(2);
    assert!(session.is_quitting());
}

fn advance(session: &SessionHandle) {
    let target = session.status().transport.position + 0.035;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if session.status().transport.position >= target {
            return;
        }
        assert!(Instant::now() < deadline, "silent clock did not advance");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn records_keyboard_notes_and_releases_them_at_input_boundaries() {
    let (session, mut ui) = window();
    command(&session, "track arm", &["t2"]);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::M);
    ui.step();
    command(&session, "record", &[]);

    for (key, release) in [
        (Key::A, None),
        (Key::W, Some(Key::X)),
        (Key::Semicolon, Some(Key::M)),
        (Key::P, None),
    ] {
        if key == Key::P {
            ui.key_press_modifiers(Modifiers::SHIFT, Key::M);
            ui.step();
        }
        advance(&session);
        ui.key_down(key);
        ui.step();
        advance(&session);
        ui.key_down(key); // A second key-down without release is an OS repeat.
        ui.step();
        match release {
            Some(Key::M) => ui.key_press_modifiers(Modifiers::SHIFT, Key::M),
            Some(octave) => ui.key_press(octave),
            None if key == Key::P => {
                ui.input_mut().focused = false;
                ui.event(Event::WindowFocused(false));
            }
            None => ui.key_up_modifiers(Modifiers::CTRL, key),
        }
        ui.step();
        advance(&session);
    }
    ui.input_mut().focused = true;
    ui.key_press(Key::Colon);
    ui.key_down(Key::A);
    ui.event(Event::Text("a".into()));
    ui.step();
    assert!(ui.query_all_by_value("a").any(|node| node.is_focused()));
    advance(&session);
    ui.key_up(Key::A);
    ui.key_press(Key::Escape);
    ui.step();

    let stop = session.status().transport.position;
    command(&session, "stop", &[]);
    let project = session.snapshot();
    assert_eq!(project.tracks()[0].notes(), Vec::<&ff_core::Note>::new());
    let notes = project.tracks()[1].notes();
    assert_eq!(
        notes
            .iter()
            .map(|note| (note.pitch().midi(), note.vel()))
            .collect::<Vec<_>>(),
        [(48, 100), (49, 100), (76, 100), (75, 100)]
    );
    assert!(notes.windows(2).all(|pair| pair[0].end() < pair[1].start()));
    assert!(notes[3].end().beats() < stop - 0.015);
}
