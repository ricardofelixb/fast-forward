//! One track-effects chain is visible on both track kinds and uses live undo.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use patch::{execute, frame, press, session};

#[test]
fn shared_chain_follows_track_selection_and_cli_order() {
    let handle = session();
    execute(&handle, "track add", &["Audio", "--audio"]);
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    ui.get_by_label_contains("Track effects").click();
    ui.run();
    ui.get_by_label("1. EQ");
    ui.get_by_label("Add compressor").click();
    ui.run();
    ui.get_by_label("2. Compressor");
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 2);

    execute(&handle, "track insert move", &["t1", "i2", "1"]);
    ui.run();
    ui.get_by_label("1. Compressor");
    ui.get_by_label("2. EQ");
    ui.get_by_label("Select 1. Compressor").click();
    ui.run();
    ui.get_by_label("Bypass").click();
    ui.run();
    assert!(handle.snapshot().tracks()[0].inserts()[0].bypassed());
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert!(!handle.snapshot().tracks()[0].inserts()[0].bypassed());

    press(&mut ui, Key::Escape);
    ui.get_by_label("Audio").click();
    ui.run();
    assert!(ui.query_by_label("1. Compressor").is_none());
    ui.get_by_label("No inserts");
    ui.get_by_label("Add EQ").click();
    ui.run();
    ui.get_by_label("1. EQ");
    assert_eq!(handle.snapshot().tracks()[1].inserts().len(), 1);
    ui.get_by_label("Remove insert").click();
    ui.run();
    assert!(handle.snapshot().tracks()[1].inserts().is_empty());
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 2);
}
