//! Keyboard and project updates in the same UI used by the native window.
#![forbid(unsafe_code)]

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, ViewportCommand,
    ViewportEvent, ViewportId, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{Command, TrackKind, registry};
use ff_engine::{Session, audio::AudioOptions};
use ff_ui::{APP_ID, App, UiOptions, shortcut_commands};

#[test]
fn wayland_app_id_matches_the_launcher_entry() {
    assert_eq!(APP_ID, "fast-forward");
}

fn options() -> UiOptions {
    UiOptions {
        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
        controller: None,
    }
}

#[test]
fn adds_midi_and_audio_tracks_from_the_arrangement_and_mixer() {
    for focus_key in [None, Some(Key::X)] {
        let handle = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .unwrap();
        let mut app = None;
        let mut ui = Harness::new_ui(|ui| {
            app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
                .show(ui);
        });
        if let Some(key) = focus_key {
            ui.key_press(key);
            ui.step();
        }
        assert_eq!(handle.snapshot().tracks(), []);

        ui.key_press(Key::A);
        ui.step();
        let midi_only = handle.snapshot();
        assert_eq!(midi_only.tracks().len(), 1, "focus key: {focus_key:?}");
        assert_eq!(midi_only.tracks()[0].kind(), TrackKind::Notes);

        ui.key_press_modifiers(Modifiers::SHIFT, Key::A);
        ui.step();
        let both = handle.snapshot();
        assert_eq!(both.tracks().len(), 2, "focus key: {focus_key:?}");
        assert_eq!(both.tracks()[1].kind(), TrackKind::Audio);
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    }
}

#[test]
fn keyboard_and_other_clients_change_the_same_project() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let add = || Command::parse_text("track add", &[]).unwrap().into();
    handle.execute(add()).result.unwrap();
    handle.execute(add()).result.unwrap();
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    let meter = harness.get_by_label("Master meter").rect();
    assert!(meter.width() > 2.0 * meter.height() && meter.bottom() < 40.0);
    harness.get_by_label_contains("t1 ");
    harness.get_by_label_contains("t2 ");
    harness.key_press(Key::ArrowDown);
    harness.step();
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    harness.key_press(Key::M);
    harness.step();
    assert!(handle.snapshot().tracks()[1].muted());
    handle.execute(Command::Undo.into()).result.unwrap();
    assert!(!handle.snapshot().tracks()[1].muted());
    let other = handle.clone();
    other.execute(add()).result.unwrap();
    harness.step();
    harness.get_by_label_contains("t3 ");
    harness.key_press(Key::Space);
    harness.step();
    assert!(handle.status().transport.playing);
    harness.key_press(Key::Q);
    harness.step();
    assert!(harness.query_by_label("Unsaved changes:").is_none());
    assert!(!handle.is_quitting());
    assert!(handle.status().dirty);

    harness
        .input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    harness.get_by_label("Unsaved changes:");
    assert!(!handle.is_quitting());
    harness.key_down(Key::D);
    harness.step();
    assert!(handle.is_quitting());
    assert!(
        harness.output().viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::Close)
    );
}

#[test]
fn playing_a_saved_clap_track_warns_with_the_inspector_closed() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("clap.ffp");
    std::fs::write(
        &song,
        include_str!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let handle = Session::start_with_options(
        Some(song),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut app = None;
    let mut ui = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    ui.key_press(Key::Space);
    ui.step();
    ui.get_by_label_contains("live playback unavailable for CLAP");
    assert!(handle.status().transport.playing);
}

#[test]
fn untouched_starter_project_closes_without_a_discard_prompt() {
    let handle = Session::open_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut app = None;
    let mut ui = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    ui.get_by_label_contains("> t1 MIDI  init");
    ui.get_by_label_contains("t2 Audio  audio");
    assert!(ui.query_by_label_contains("> t2 Audio").is_none());
    ui.input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    ui.step();
    assert!(handle.is_quitting());
    assert!(
        ui.output().viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::Close)
    );
}

#[test]
fn window_close_over_shortcut_help_accepts_discard() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    handle
        .execute(Command::parse_text("track add", &[]).unwrap().into())
        .result
        .unwrap();
    let mut app = None;
    let mut ui = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    ui.key_press(Key::Questionmark);
    ui.run();
    ui.get_by_label("Show all");

    ui.input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    ui.step();
    ui.get_by_label("Unsaved changes:");
    assert!(!handle.is_quitting());

    ui.key_press(Key::D);
    ui.step();
    assert!(handle.is_quitting());
    assert!(ui.query_by_label("Show all").is_none());
}

const FIT_ALL_HELP_ROWS: f32 = 1360.0;
const PLAY_HELP: &str = "Play from playhead / stop";
const HELP_ROWS: [&str; 42] = [
    "Ctrl+O",
    "Open song",
    "Ctrl+S",
    "Save song",
    "A",
    "Add MIDI track",
    "Shift+A",
    "Add audio track",
    "Rename track",
    "Solo / unsolo",
    "Pan left 0.1",
    "Pan right 0.1",
    "Arrangement",
    "Move bar cursor",
    "Seek to bar cursor",
    "Open clip view (add if empty)",
    "Pick audio to import at bar cursor",
    "Set audio clip gain",
    "Set audio clip fades",
    "Set incoming crossfade",
    "Trim audio clip start by one bar",
    "Switch Clip / Device view",
    "Resize detail/mixer or edge",
    "Ctrl+C",
    "Copy selected notes",
    "Paste at the cursor",
    "Paste clips at the playhead",
    "Disable / enable selected clips",
    "Duplicate clip after its span",
    "Set loop to clip span",
    "Tracks / bars; Shift pans time",
    "Zoom track height",
    "Raise / lower audio clip gain by 1 dB",
    "Automation",
    "Type an exact breakpoint value",
    "Leave automation mode",
    "Select volume, pan or send",
    "Toggle master limiter",
    "Shift+R",
    "Add a reverb return",
    "Remove selected track or return",
    "Copy factory patch and edit / cancel",
];

#[test]
fn keys_fit_side_by_side_and_scroll_when_the_window_shrinks() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut app = None;
    let mut ui = Harness::builder()
        .with_size(vec2(940.0, FIT_ALL_HELP_ROWS))
        .build_ui(|ui| {
            app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
                .show(ui);
        });
    ui.key_press(Key::Questionmark);
    ui.run_steps(4);

    ui.get_by_label("Arrangement");
    assert!(ui.query_by_label("Piano roll").is_none());
    assert!(ui.get_by_label("Show all").is_focused());
    ui.key_press(Key::Enter);
    ui.run_steps(4);

    let general = ui.get_by_label("General / transport").rect();
    ui.get_by_label("Alt+A");
    let roll = ui.get_by_label("Piano roll").rect();
    assert!(roll.left() > general.right() && (roll.top() - general.top()).abs() < 1.0);
    let undo = ui.get_by_label("Undo").rect();
    let redo = ui.get_by_label("Redo").rect();
    let chord = ui.get_by_label("Ctrl+Shift+Z").rect();
    assert!((undo.left() - redo.left()).abs() < 1.0 && chord.right() < redo.left());

    let first = ui.get_by_label(PLAY_HELP).rect();
    for label in HELP_ROWS {
        let row = ui.get_by_label(label).rect();
        assert!(row.bottom() < FIT_ALL_HELP_ROWS, "{label}: {row:?}");
    }
    ui.hover_at(first.center());
    let down = || Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -2400.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    };
    ui.event(down());
    ui.run_steps(4);
    assert_eq!(ui.get_by_label(PLAY_HELP).rect(), first);

    ui.set_size(vec2(390.0, 280.0));
    ui.run_steps(4);
    let general = ui.get_by_label("General / transport").rect();
    let roll = ui.get_by_label("Piano roll").rect();
    assert!(roll.top() > general.bottom() && (roll.left() - general.left()).abs() < 1.0);
    assert!(ui.get_by_label("Show fewer").rect().right() <= 390.0);

    ui.key_press(Key::End);
    ui.run_steps(4);
    let last = ui.get_by_label("Return from search to results").rect();
    assert!(last.top() > ui.get_by_label("Keys").rect().bottom() && last.bottom() < 280.0);
    ui.key_press(Key::Escape);
    ui.step();
    assert!(ui.query_by_label("Keys").is_none());
}

#[test]
fn shortcut_help_follows_focus_and_does_not_handle_pane_input() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for (name, args) in [
        ("track add", &["Lead"][..]),
        ("clip add", &["t1", "0", "4"][..]),
    ] {
        handle
            .execute(Command::parse_text(name, args).unwrap().into())
            .result
            .unwrap();
    }
    let before = handle.status();
    let mut app = None;
    let mut ui = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    let mut check = |keys: &[Key], expected: &str, hidden: &str, dismiss: Key| {
        for key in keys.iter().copied().chain([Key::Questionmark]) {
            ui.key_press(key);
            ui.run();
        }
        ui.get_by_label(expected);
        assert!(ui.query_by_label(hidden).is_none());
        ui.key_press(Key::Delete);
        ui.run();
        ui.key_press(dismiss);
        ui.run();
        assert!(ui.query_by_label("Show all").is_none());
    };
    check(&[], "Arrangement", "Automation", Key::Escape);
    check(
        &[Key::E],
        "Automation",
        "Move bar cursor",
        Key::Questionmark,
    );
    check(
        &[Key::E, Key::Enter],
        "Snap notes to the song scale",
        "Arrangement",
        Key::Escape,
    );
    check(&[Key::Tab], "Arrangement", "Piano roll", Key::Escape);
    check(
        &[Key::X],
        "Toggle master limiter",
        "Arrangement",
        Key::Escape,
    );
    // Close Mixer (Esc), close Clip View (I), open Device View (I), focus Detail (Tab).
    check(
        &[Key::Escape, Key::I, Key::I, Key::Tab],
        "Type an exact value",
        "Toggle master limiter",
        Key::Escape,
    );
    let after = handle.status();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.undo_depth, before.undo_depth);
    assert_eq!(after.armed, before.armed);
    assert!(!after.transport.playing);
}

#[test]
fn tab_reaches_the_mixer_only_while_it_is_open() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for _ in 0..2 {
        handle
            .execute(Command::parse_text("track add", &[]).unwrap().into())
            .result
            .unwrap();
    }
    let mut app = None;
    let mut ui = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    for key in [Key::X, Key::Tab, Key::Tab, Key::Escape] {
        ui.key_press(key);
        ui.step();
    }
    assert!(ui.query_by_label("Mixer").is_none());
    ui.key_press(Key::ArrowDown);
    ui.step();
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));

    for key in [Key::Tab, Key::ArrowUp] {
        ui.key_press(key);
        ui.step();
    }
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
}

#[test]
fn shortcuts_name_registry_commands() {
    let commands: Vec<_> = shortcut_commands().collect();
    for expected in [
        "seek",
        "clip add",
        "clip move",
        "track arm",
        "clip copy",
        "clip length",
        "clip loop",
        "clip remove",
        "loop set",
    ] {
        assert!(commands.contains(&expected), "missing {expected}");
    }
    for command in commands {
        assert!(
            registry().iter().any(|spec| spec.name == command),
            "{command}"
        );
    }
}
