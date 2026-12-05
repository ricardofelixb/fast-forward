//! Arrangement shortcuts against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the window fixture, not the piano roll's notes"
)]
mod roll;

use egui::{Key, Modifiers};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_engine::SessionHandle;
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key, modifiers: Modifiers) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn arrangement() -> (SessionHandle, Window) {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab, Modifiers::NONE);
    (handle, ui)
}

#[test]
fn enter_adds_one_bar_then_focuses_the_roll() {
    let (handle, mut ui) = arrangement();
    let base = handle.status().undo_depth;
    press(&mut ui, Key::Enter, Modifiers::NONE);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t1");
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(clip.length(), Ticks::BAR);
    ui.get_by_label("bar 1  c1");

    press(&mut ui, Key::Enter, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, base + 1);
    press(&mut ui, Key::Enter, Modifiers::NONE);
    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].clips().len(), 1);
    assert_eq!(project.clip("c1").unwrap().1.notes().len(), 1);
}
