//! The roll clipboard copies note IDs without editing the session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Event, Key, Modifiers};
use egui_kittest::{Harness, kittest::Queryable};
use ff_engine::SessionHandle;
use ff_ui::App;
use roll::{execute, focus_roll, frame, notes_painted};

fn phrase(handle: &SessionHandle) {
    execute(handle, "clip add", &["t1", "0", "4"]);
    execute(handle, "note add", &["t1", "C4", "0", "0.25", "--vel", "127"]);
    execute(handle, "note add", &["t1", "E4", "0.5", "0.75", "--vel", "110"]);
}

fn press(ui: &mut Harness<'_, Option<App>>, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

#[test]
fn copying_in_the_roll_does_not_edit_the_session_or_toggle_the_click() {
    let handle = roll::session();
    phrase(&handle);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("phrase.ffp");
    execute(&handle, "save", &[path.to_str().unwrap()]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    assert_eq!(notes_painted(&ui).count(), 1);
    press(&mut ui, Modifiers::CTRL, Key::A);
    let base = handle.status();
    assert!(!base.dirty);
    assert!(!base.click);

    ui.event(Event::Copy);
    ui.step();
    ui.get_by_label("Copied 2 notes.");
    assert_eq!(handle.status(), base);

    press(&mut ui, Modifiers::CTRL, Key::C);
    ui.get_by_label("Copied 2 notes.");
    assert_eq!(handle.status(), base);
}
