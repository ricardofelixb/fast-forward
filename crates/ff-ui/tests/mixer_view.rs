//! The keyboard drawer switches between the mixer and the piano roll.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "the window fixture also supplies helpers for other tests"
)]
mod roll;

use egui::Key;
use egui_kittest::kittest::Queryable;
use roll::{execute, frame, session};

#[test]
fn x_toggles_the_mixer_and_enter_on_a_clip_replaces_it_with_the_roll() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    let mut ui = frame(&handle);
    for open in [true, false] {
        ui.key_press(Key::X);
        ui.step();
        assert_eq!(ui.query_by_label("Mixer").is_some(), open);
    }
    roll::focus_roll(&mut ui);
    assert!(roll::notes_painted(&ui).count() > 0);
    ui.key_press(Key::X);
    ui.step();
    ui.get_by_label("Mixer");
    assert_eq!(roll::notes_painted(&ui).count(), 0);
    for key in [Key::Tab, Key::Tab, Key::Enter] {
        ui.key_press(key);
        ui.step();
    }
    assert!(ui.query_by_label("Mixer").is_none());
    assert!(roll::notes_painted(&ui).count() > 0);
}
