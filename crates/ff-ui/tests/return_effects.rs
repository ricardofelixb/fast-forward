//! The right inspector follows the selected mixer strip.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use egui::Key;
use egui_kittest::kittest::{NodeT, Queryable};
use patch::{execute, frame, press, session};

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
    ui.get_by_label("1. Reverb");
    assert!(ui.query_by_label_contains("Track effects").is_none());

    ui.get_by_label("Add effect…").click();
    ui.run();
    for label in [
        "Drive",
        "Delay",
        "Reverb",
        "Chorus",
        "Plugins",
        "Fixture Effect",
    ] {
        ui.get_by_label(label);
    }
    assert!(ui.query_by_label_contains("Fixture Synth").is_none());
    ui.get_by_label("Fixture Effect").click();
    ui.run();
    ui.get_by_label("2. Fixture Effect");
    let project = handle.snapshot();
    let effect = &project.returns()[0].effects()[1];
    assert_eq!(effect.id(), "i2");
    assert_eq!(effect.clap().unwrap().clap_id(), "ff.effect");

    press(&mut ui, Key::Escape);
    press(&mut ui, Key::ArrowLeft);
    ui.run();
    assert!(ui.query_by_label("Return effects").is_none());
    ui.get_by_label_contains("Track effects");

    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::ArrowRight);
    ui.run();
    ui.get_by_label("No effects");
    press(&mut ui, Key::ArrowRight);
    ui.run();
    ui.get_by_label_contains("Track effects");
    press(&mut ui, Key::ArrowLeft);
    ui.run();
    ui.get_by_label("No effects");
    press(&mut ui, Key::X);
    ui.run();
    ui.get_by_label_contains("Track effects");
}
