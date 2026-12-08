//! Settings keyboard and pointer routing in a device-free live session.
#![forbid(unsafe_code)]

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::{Harness, kittest::Queryable};
use patch::{execute, frame, press, session};

fn chord(key: Key, modifiers: Modifiers) -> impl Iterator<Item = Event> {
    [true, false].into_iter().map(move |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    })
}

fn click_second_track(ui: &mut Harness<'_>) {
    let pos = ui.get_by_label_contains("t2 Second track").rect().center();
    let events = &mut ui.input_mut().events;
    events.push(Event::PointerMoved(pos));
    events.extend([true, false].map(|pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }));
}

#[test]
fn settings_blocks_pane_input_and_escape_returns_to_the_timeline() {
    let handle = session();
    execute(&handle, "track add", &["Second track"]);
    execute(&handle, "track arm", &["t1"]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c1", "3"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    click_second_track(&mut ui);
    ui.input_mut()
        .events
        .extend(chord(Key::Comma, Modifiers::CTRL).chain(chord(Key::Comma, Modifiers::NONE)));
    ui.run();
    ui.get_by_label("Settings");
    ui.get_by_label("Details");
    ui.get_by_label("Silent: disabled by --no-audio");
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);

    for key in [Key::Tab, Key::Comma, Key::B, Key::Space] {
        press(&mut ui, key);
    }
    ui.get_by_label("Settings");
    assert!(!handle.status().transport.playing);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);
    ui.get_by_label("Refresh inputs");
    press(&mut ui, Key::Escape);
    ui.get_by_label("Settings");

    click_second_track(&mut ui);
    ui.input_mut()
        .events
        .extend(chord(Key::Escape, Modifiers::NONE).chain(chord(Key::Comma, Modifiers::NONE)));
    ui.run();
    assert!(ui.query_by_label("Settings").is_none());
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::Comma);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 2);
}

home::test_in_temporary_home!(settings_does_not_open_over_help_or_the_instrument_picker {
    let mut ui = frame(&session());
    press(&mut ui, Key::Questionmark);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    ui.run();
    ui.get_by_label("Keys");
    press(&mut ui, Key::Enter);
    ui.get_by_label("Ctrl+,");
    ui.get_by_label("Audio input and output settings");
    assert!(ui.query_by_label("Settings").is_none());
    press(&mut ui, Key::Escape);

    press(&mut ui, Key::B);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    ui.run();
    ui.get_by_label_contains("Instrument  t1");
    assert!(ui.query_by_label("Settings").is_none());
});
