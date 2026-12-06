//! Keyboard search owns text events without editing or previewing a track.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Event, Key, Modifiers, Role};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use patch::{execute, frame, press, session};

fn type_key(ui: &mut Harness<'_>, key: Key, text: &str) {
    // egui-winit sends the key and its text in the same frame.
    ui.input_mut().events.extend([
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text(text.into()),
    ]);
}

#[test]
fn typing_keeps_shortcuts_in_the_field_until_enter_moves_to_results() {
    let handle = session();
    execute(&handle, "patch new", &["bjk-pad"]);
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    for (key, text) in [
        (Key::Slash, "/"),
        (Key::B, "b"),
        (Key::J, "j"),
        (Key::K, "k"),
        (Key::Space, " "),
        (Key::Q, "q"),
    ] {
        type_key(&mut ui, key, text);
    }
    ui.step();
    ui.get(By::new().role(Role::TextInput).value("bjk q"));
    ui.get_by_label("No matching sounds");
    assert!(!handle.status().transport.playing);
    assert!(!handle.is_quitting());

    press(&mut ui, Key::Backspace);
    ui.get(By::new().role(Role::TextInput).value("bjk "));
    ui.get_by_label_contains(">   bjk-pad");
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains(">   bjk-pad");
    assert!(ui.query_by_label_contains("Playing ").is_none());
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.snapshot().tracks()[0].patch(), "init");

    press(&mut ui, Key::Enter);
    assert!(ui.query_by_label_contains("Instrument  t1").is_none());
    assert_eq!(handle.snapshot().tracks()[0].patch(), "bjk-pad");
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
}
