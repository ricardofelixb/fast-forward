//! The right inspector follows the selected mixer strip.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use std::fs;

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use patch::{execute, frame, press, session};
use serde_json::json;

#[test]
fn return_panel_follows_the_mixer_and_adds_from_the_effect_catalog() {
    if !plugin::in_fixture("return_panel_follows_the_mixer_and_adds_from_the_effect_catalog") {
        return;
    }
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    execute(&handle, "return add", &["Room", "--effect", "reverb"]);
    execute(&handle, "return add", &["Empty"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    press(&mut ui, Key::X);
    press(&mut ui, Key::ArrowRight);
    ui.run();
    ui.get_by_label("Return effects");
    ui.get_by_label("Collapse Reverb");
    assert!(ui.query_by_label("Collapse Instrument").is_none());
    assert!(ui.query_by_label("Collapse EQ").is_none());

    ui.get_by_label("Add effect…").click();
    ui.run();
    let mut previous_top = f32::NEG_INFINITY;
    for label in [
        "EQ",
        "Compressor",
        "Drive",
        "Delay",
        "Reverb",
        "Chorus",
        "Plugins",
        "Fixture Effect",
    ] {
        let top = ui.get_by_label(label).rect().top();
        assert!(top > previous_top, "{label} is out of order");
        previous_top = top;
    }
    assert!(ui.query_by_label_contains("Fixture Synth").is_none());
    ui.get_by_label("Fixture Effect").click();
    ui.run();
    ui.get_by_label("Collapse Fixture Effect");
    let project = handle.snapshot();
    let effect = &project.returns()[0].effects()[1];
    assert_eq!(effect.id(), "i2");
    assert_eq!(effect.clap().unwrap().clap_id(), "ff.effect");
    assert!(
        !ui.get_by_label("Move Fixture Effect earlier")
            .accesskit_node()
            .is_disabled()
    );
    ui.get_by_label("Open editor").click();
    ui.run();
    // No audio device is open, so the error reports which target was resolved.
    ui.get_by_label_contains("i2: ");
    ui.get_by_label_contains("session with audio output");

    ui.get_by_label("Bypass Fixture Effect").click();
    ui.run();
    assert!(handle.snapshot().returns()[0].effects()[1].bypassed());
    ui.get_by_label("Enable Fixture Effect").click();
    ui.run();
    assert!(!handle.snapshot().returns()[0].effects()[1].bypassed());
    ui.get_by_label("Bypass Fixture Effect").click();
    ui.run();
    ui.get_by_label("Move Fixture Effect earlier").click();
    ui.run();
    assert_eq!(handle.snapshot().returns()[0].effects()[0].id(), "i2");
    ui.get_by_label("Move Fixture Effect later").click();
    ui.run();
    let before_remove = handle.snapshot();
    assert_eq!(before_remove.returns()[0].effects()[1].id(), "i2");
    assert!(before_remove.returns()[0].effects()[1].bypassed());
    ui.get_by_label("Remove Fixture Effect").click();
    ui.run();
    assert_eq!(handle.snapshot().returns()[0].effects().len(), 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(
        handle.snapshot().returns()[0].effects(),
        before_remove.returns()[0].effects()
    );
    ui.get_by_label("Enable Fixture Effect");
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::ArrowLeft);
    ui.run();
    assert!(ui.query_by_label("Return effects").is_none());
    ui.get_by_label("Collapse EQ");

    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::ArrowRight);
    ui.run();
    ui.get_by_label("No effects");
    press(&mut ui, Key::ArrowRight);
    ui.run();
    ui.get_by_label("Master effects");
    press(&mut ui, Key::ArrowLeft);
    ui.run();
    ui.get_by_label("No effects");
    // The selection is window-wide, so closing the mixer keeps the return inspected.
    press(&mut ui, Key::X);
    ui.run();
    ui.get_by_label("No effects");
}

#[test]
fn missing_return_plugin_shows_its_descriptor_without_an_editor() {
    let handle = session();
    execute(&handle, "return add", &["Room"]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    handle.snapshot().save(&file).unwrap();
    let mut song: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    song["returns"][0]["effects"] = json!([
        {"id":"i1", "bypassed":false, "kind":"clap", "clap_id":"ff.fixture.missing"}
    ]);
    song["next_id"]["insert"] = json!(2);
    fs::write(&file, serde_json::to_vec(&song).unwrap()).unwrap();
    execute(&handle, "open", &[file.to_str().unwrap(), "--discard"]);

    let mut ui = frame(&handle);
    press(&mut ui, Key::X);
    press(&mut ui, Key::ArrowRight);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    ui.get_by_label("Collapse ff.fixture.missing");
    ui.get_by_label("Plugin missing");
    ui.get_by_label_contains("Install this CLAP plugin and restart Fast Forward");
    assert!(ui.query_by_label("Open editor").is_none());
}

#[test]
fn alt_e_opens_the_return_panel_and_keyboard_adds_a_delay() {
    let handle = session();
    execute(&handle, "return add", &["Room", "--effect", "reverb"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::X);
    press(&mut ui, Key::ArrowRight);
    assert!(ui.query_by_label("Return effects").is_none());
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    assert!(ui.get_by_label("Collapse Reverb").is_focused());
    ui.get_by_label("Add effect…").focus();
    ui.run();
    assert!(ui.get_by_label("Add effect…").is_focused());
    press(&mut ui, Key::Enter);
    assert!(ui.get_by_label("EQ").is_focused());
    press(&mut ui, Key::Escape);
    assert!(ui.get_by_label("Add effect…").is_focused());
    assert!(ui.query_by_label("EQ").is_none());

    press(&mut ui, Key::Enter);
    for _ in 0..3 {
        press(&mut ui, Key::ArrowDown);
    }
    assert!(ui.get_by_label("Delay").is_focused());
    press(&mut ui, Key::Enter);
    ui.run();
    assert!(ui.get_by_label("Collapse Delay").is_focused());
    assert!(
        !ui.get_by_label("Move Delay earlier")
            .accesskit_node()
            .is_disabled()
    );
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().returns()[0].effects().len(), 1);
}
