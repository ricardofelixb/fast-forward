//! Settings keyboard and pointer routing in a device-free live session.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use patch::{execute, frame, press, session};

#[test]
fn settings_blocks_pane_input_and_escape_returns_to_the_timeline() {
    let handle = session();
    execute(&handle, "track add", &["Second track"]);
    execute(&handle, "track arm", &["t1"]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c1", "3"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    let track = ui.get_by_label_contains("t2 Second track");
    track.click();
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    ui.key_press(Key::Comma);
    ui.run();
    ui.get_by_label("Settings");
    ui.get_by_label("Audio output");
    ui.get_by_label("Silent: disabled by --no-audio");
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);

    for key in [Key::Tab, Key::Comma, Key::B, Key::Space] {
        press(&mut ui, key);
    }
    ui.get_by_label("Settings");
    assert!(!handle.status().transport.playing);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);

    ui.get_by_label_contains("t2 Second track").click();
    press(&mut ui, Key::Escape);
    assert!(ui.query_by_label("Settings").is_none());
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::Comma);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 2);
}
