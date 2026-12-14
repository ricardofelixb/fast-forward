//! The inspector opens the selected track's live CLAP editor.
#![forbid(unsafe_code)]

#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "fixtures/patch.rs"]
mod patch;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use std::fs;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use ff_clap::test_editor::{Call, recording_window};
use ff_engine::Session;
use no_input::NoInput;
use patch::{execute, frame, press, session};
use serde_json::{Value, json};

const SONG: &str = include_str!("../../ff-engine/tests/fixtures/plugin-track.ffp");

#[test]
fn editor_opens_once_per_action_on_the_selected_live_track() {
    if !plugin::in_fixture("editor_opens_once_per_action_on_the_selected_live_track") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(SONG).unwrap();
    song["tracks"][0]["patch"] = json!("factory:drums");
    song["tracks"][1]["patch"] = json!({"clap_id":"ff.fixture.gui"});
    fs::write(&file, song.to_string()).unwrap();
    let handle = Session::start_with_input(Some(file), false, NoInput).unwrap();
    let mut ui = frame(&handle);
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::I);
    ui.get_by_label("Fixture GUI Synth");
    ui.get_by_label("ff.fixture.gui");
    ui.get_by_label("Collapse CLAP Instrument");
    assert!(ui.query_by_label_contains("Bypass ").is_none());
    assert!(ui.query_by_label("Routing").is_none());
    assert!(!ui.get_by_label("Open editor").is_focused());
    press(&mut ui, Key::Tab);
    assert!(ui.get_by_label("Open editor").is_focused());
    press(&mut ui, Key::Enter);
    ui.run();
    ui.get_by_label_contains("XWayland");
    ui.get_by_label_contains("DISPLAY");

    let before = handle.snapshot();
    let (_window, calls) = recording_window(None);
    press(&mut ui, Key::Enter);
    ui.run();
    assert_eq!(
        calls.try_iter().collect::<Vec<_>>(),
        [
            Call::Window,
            Call::Create,
            Call::SizeHints((320, 200), (320, 200), true),
            Call::Resize(320, 200),
            Call::Parent,
            Call::Map,
            Call::Show
        ]
    );
    ui.get_by_label_contains("Opened editor for t2");
    ui.get_by_label("Open editor").click();
    ui.run();
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [Call::Raise]);
    assert_eq!(handle.snapshot(), before);
    assert!(!handle.status().dirty);

    press(&mut ui, Key::Tab);
    press(&mut ui, Key::ArrowUp);
    ui.get_by_label("Collapse Drum Kit");
    ui.get_by_label("Copy kit");
    assert!(ui.query_by_label_contains("Bypass ").is_none());
    assert!(ui.query_by_label("Open editor").is_none());
    execute(&handle, "quit", &[]);
}

#[test]
fn missing_instrument_keeps_its_id_and_state_without_patch_controls() {
    if !plugin::in_fixture("missing_instrument_keeps_its_id_and_state_without_patch_controls") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(SONG).unwrap();
    song["tracks"][1]["patch"]["state"] = json!("AQID");
    fs::write(&file, song.to_string()).unwrap();
    let handle = session();
    execute(&handle, "open", &[file.to_str().unwrap(), "--discard"]);
    let before = handle.snapshot();
    let mut ui = frame(&handle);
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::I);
    ui.get_by_label("ff.fixture.missing");
    ui.get_by_label_contains("Plugin missing");
    ui.get_by_label_contains("plugin list");
    ui.get_by_label_contains("track plugin");
    assert!(ui.query_by_label("Open editor").is_none());
    assert!(ui.query_by_label("Routing").is_none());
    ui.get_by_label("Assign kit");
    press(&mut ui, Key::Tab);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::K);
    ui.run();
    ui.get_by_label_contains("drums (factory)");
    press(&mut ui, Key::Escape);
    assert_eq!(handle.snapshot(), before);
    assert!(!handle.status().dirty);
}
