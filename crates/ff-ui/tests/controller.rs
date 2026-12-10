//! Komplete Kontrol requests use the same window input paths as computer keys.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use std::{cell::Cell, sync::mpsc, thread};

use egui::{Key, RawInput};
use egui_kittest::{Harness, kittest::Queryable};
use ff_engine::{SessionHandle, UiKey, UiRequest};
use ff_ui::App;

fn window(handle: &SessionHandle) -> (Harness<'static, Option<App>>, mpsc::Sender<UiRequest>) {
    let (sender, receiver) = mpsc::channel();
    let receiver = Cell::new(Some(receiver));
    let ui = roll::frame_with(handle, move |app| {
        app.with_controller(receiver.take().expect("build the window only once"))
    });
    (ui, sender)
}

fn request(
    ui: &mut Harness<'_, Option<App>>,
    sender: &mpsc::Sender<UiRequest>,
    request: UiRequest,
) {
    thread::scope(|worker| {
        worker
            .spawn(move || sender.send(request).expect("window is attached"))
            .join()
            .expect("controller thread sent a request");
    });
    let ctx = ui.ctx.clone();
    let mut input = RawInput::default();
    let app = ui.state_mut().as_mut().expect("first frame built the app");
    eframe::App::raw_input_hook(app, &ctx, &mut input);
    ui.input_mut().events.extend(input.events);
    ui.step();
}

#[test]
fn browser_targets_the_armed_track_and_encoder_pushes_choose_the_same_sound_as_keys() {
    let handle = roll::session();
    roll::execute(&handle, "track add", &["Lead"]);
    roll::execute(&handle, "track arm", &["t2"]);
    let before = handle.snapshot();
    let mut keyboard = roll::frame(&handle);
    for key in [Key::B, Key::ArrowDown, Key::Enter] {
        keyboard.key_press(key);
        keyboard.step();
    }
    let keyboard_choice = handle.snapshot();
    assert_ne!(keyboard_choice, before);
    roll::execute(&handle, "undo", &[]);

    let (mut ui, sender) = window(&handle);
    request(
        &mut ui,
        &sender,
        UiRequest::Browser {
            track: handle.status().armed,
        },
    );
    ui.run();
    ui.get_by_label_contains("Instrument  t2");
    request(&mut ui, &sender, UiRequest::Key(UiKey::Down));
    request(&mut ui, &sender, UiRequest::Key(UiKey::Enter));
    assert!(ui.query_by_label_contains("Instrument  t2").is_none());
    assert_eq!(handle.snapshot(), keyboard_choice);
}

#[test]
fn plugin_button_opens_the_built_in_patch_panel() {
    let handle = roll::session();
    let (mut ui, sender) = window(&handle);
    assert!(ui.query_by_label("Oscillator waveform").is_none());
    request(
        &mut ui,
        &sender,
        UiRequest::PatchPanel { track: "t1".into() },
    );
    ui.get_by_label("Oscillator waveform");
}
