//! Komplete Kontrol requests use the same window input paths as computer keys.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use std::{cell::Cell, sync::mpsc, thread};

use egui::{Event, Key, Modifiers, PointerButton, RawInput};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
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

#[test]
fn quantize_snaps_only_selected_notes_to_the_current_grid_in_one_undo_step() {
    let handle = roll::session();
    for (pitch, start) in [("C4", "0.19"), ("D4", "0.58"), ("E4", "0.79")] {
        roll::execute(
            &handle,
            "note add",
            &["t1", pitch, start, "0.25", "--vel", "127"],
        );
    }
    let (mut ui, sender) = window(&handle);
    roll::focus_roll(&mut ui);
    ui.key_press(Key::CloseBracket);
    ui.step();
    let notes: Vec<_> = roll::notes_painted(&ui).collect();
    assert_eq!(notes.len(), 3);
    for (note, modifiers) in [(notes[0], Modifiers::NONE), (notes[1], Modifiers::SHIFT)] {
        let pos = note.center();
        ui.event(Event::ModifiersChanged(modifiers));
        ui.event(Event::PointerMoved(pos));
        for pressed in [true, false] {
            ui.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            });
            ui.step();
        }
    }
    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    ui.step();
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    request(
        &mut ui,
        &sender,
        UiRequest::Quantize {
            track: Some("t1".into()),
        },
    );
    ui.get_by_label("Quantized 2 notes to 1/3 beat.");
    let snapshot = handle.snapshot();
    let notes = snapshot.tracks()[0].notes();
    assert_eq!(notes[0].start(), Ticks::try_from(1.0 / 3.0).unwrap());
    assert_eq!(notes[1].start(), Ticks::try_from(2.0 / 3.0).unwrap());
    assert_eq!(notes[2], before.tracks()[0].notes()[2]);
    assert_eq!(handle.status().undo_depth, depth + 1);
    roll::execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before);
}

#[test]
fn quantize_without_a_selection_leaves_the_project_unchanged_and_prompts() {
    let handle = roll::session();
    roll::execute(&handle, "note add", &["t1", "C4", "0.19", "0.25"]);
    let (mut ui, sender) = window(&handle);
    roll::focus_roll(&mut ui);
    let before = handle.status();
    request(
        &mut ui,
        &sender,
        UiRequest::Quantize {
            track: Some("t1".into()),
        },
    );
    ui.get_by_label("Select notes to quantize");
    assert_eq!(handle.status(), before);
}
