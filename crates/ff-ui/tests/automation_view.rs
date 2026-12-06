//! Automation mode against a device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Key, Modifiers};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

#[test]
fn automation_mode_consumes_clip_edits_until_escape() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::E);
    let undo = handle.status().undo_depth;

    press(&mut ui, Key::Delete);
    press(&mut ui, Key::D);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(handle.status().undo_depth, undo);

    press(&mut ui, Key::Escape);
    press(&mut ui, Key::Delete);
    assert!(handle.snapshot().clip("c1").is_err());
    assert_eq!(handle.status().undo_depth, undo + 1);
}

#[test]
fn help_lists_automation_keys() {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::Questionmark);
    ui.get_by_label("Automation mode");
    ui.get_by_label("Next automation target");
}
