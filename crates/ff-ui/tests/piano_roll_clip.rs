//! The roll follows the timeline cursor in a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests place the timeline cursor before focusing the roll"
)]
mod roll;

use egui::Key;
use egui_kittest::Harness;
use ff_engine::SessionHandle;
use ff_ui::App;
use roll::{execute, frame, notes_painted, session};

type Window = Harness<'static, Option<App>>;

fn song() -> SessionHandle {
    let handle = session();
    for (start, notes) in [("0", ["0", "1"].as_slice()), ("8", &["8", "9", "10"])] {
        execute(&handle, "clip add", &["t1", start, "4"]);
        for beat in notes {
            execute(
                &handle,
                "note add",
                &["t1", "C4", beat, "0.5", "--vel", "127"],
            );
        }
    }
    handle
}

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

#[test]
fn roll_paints_only_the_clip_at_the_timeline_cursor() {
    let mut ui = frame(&song());
    press(&mut ui, Key::Tab);
    let first = notes_painted(&ui).next().unwrap();
    assert_eq!(notes_painted(&ui).count(), 2);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(notes_painted(&ui).count(), 0);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));
}

#[test]
fn roll_updates_after_another_client_removes_or_moves_a_clip() {
    let handle = song();
    let other = handle.clone();
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab);
    let first = notes_painted(&ui).next().unwrap();
    execute(&other, "clip remove", &["c1"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 0);

    for _ in 0..4 {
        ui.key_press(Key::ArrowRight);
    }
    ui.step();
    execute(&other, "clip move", &["c2", "16"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));

    // Bar five remains inside c2 after its start moves one beat earlier.
    execute(&other, "clip move", &["c2", "15"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));
}
