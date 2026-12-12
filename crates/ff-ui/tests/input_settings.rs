//! Exercise the Settings window with an injected input and silent output.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use std::{
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Shape, ViewportId, pos2, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use ff_core::Command;
use ff_engine::{
    Session, SessionHandle,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat,
        InputSamples, InputState, OpenedInput,
    },
};
use patch::{execute, frame, press, session};
use serde_json::Value;

const A: &str = "fake:a";
const B: &str = "fake:b";

#[derive(Default)]
struct Inventory {
    ids: Vec<&'static str>,
    opens: Vec<String>,
    lists: usize,
    callbacks: Option<(InputSamples, InputErrors)>,
}

#[derive(Clone, Default)]
struct Backend(Arc<Mutex<Inventory>>);

impl Backend {
    fn inventory(&self) -> MutexGuard<'_, Inventory> {
        self.0.lock().expect("fake inventory lock is not poisoned")
    }
}

impl InputBackend for Backend {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        let mut inventory = self.inventory();
        inventory.lists += 1;
        Ok(inventory
            .ids
            .iter()
            .map(|&id| InputDevice {
                name: "Microphone".into(),
                id: id.into(),
            })
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        let mut inventory = self.inventory();
        inventory.opens.push(id.into());
        if !inventory.ids.contains(&id) {
            return Err(InputFailure::NotFound);
        }
        OpenedInput::start(
            InputConfig {
                sample_rate_hz: if id == A { 44_100 } else { 48_000 },
                channels: 2,
                format: InputFormat::F32,
            },
            |mut samples, errors| {
                samples.f32(&[0.0; 2]);
                inventory.callbacks = Some((samples, errors));
                Ok(())
            },
        )
    }
}

fn input_status(handle: &SessionHandle) -> Value {
    handle
        .execute(
            Command::parse_text("input status", &[])
                .expect("valid command")
                .into(),
        )
        .result
        .expect("input status succeeds")
}

fn open_settings(ui: &mut Harness<'_>) {
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    ui.run();
}

fn click(ui: &mut Harness<'_>, label: &str) {
    ui.get_by_label(label).click();
    ui.run();
}

#[test]
fn selects_by_id_and_retries_explicitly_after_removal() {
    let backend = Backend::default();
    backend.inventory().ids = vec![B, A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    let before = handle.status();
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    click(&mut ui, "Input device");
    ui.get_by_label("Microphone [fake:a]");
    ui.get_by_label("Microphone [fake:b]");
    assert_eq!(backend.inventory().opens, Vec::<String>::new());

    backend.inventory().ids = vec![A, B];
    click(&mut ui, "Refresh inputs");
    assert_eq!(backend.inventory().lists, 2);
    assert_eq!(backend.inventory().opens, Vec::<String>::new());
    click(&mut ui, "Microphone [fake:b]");
    let status = input_status(&handle);
    assert_eq!(status["selected"], B);
    assert_eq!(status["config"]["sample_rate_hz"], 48_000);
    click(&mut ui, "Details");
    ui.get_by_label("48000 Hz");
    ui.get_by_label("2 channels");

    click(&mut ui, "Input device");
    backend.inventory().ids = vec![B];
    click(&mut ui, "Microphone [fake:a]");
    ui.get_by_label("Pinned input device not found.");
    assert_eq!(input_status(&handle)["selected"], A);
    assert_eq!(input_status(&handle)["state"], "error");
    backend.inventory().ids = vec![A, B];
    click(&mut ui, "Input device");
    assert_eq!(backend.inventory().lists, 2);
    click(&mut ui, "Refresh inputs");
    assert_eq!(backend.inventory().lists, 3);
    assert_eq!(backend.inventory().opens, [B, A]);
    click(&mut ui, "Microphone [fake:a]");
    assert_eq!(input_status(&handle)["state"], "active");
    assert_eq!(backend.inventory().opens, [B, A, A]);
    ui.get_by_label("44100 Hz");

    click(&mut ui, "Input device");
    press(&mut ui, Key::Escape);
    ui.run();
    ui.get_by_label("Settings");
    assert!(ui.query_by_label("Refresh inputs").is_none());
    assert_eq!(input_status(&handle)["selected"], A);
    assert!(ui.get_by_label("Input device").is_focused());
    click(&mut ui, "Input device");
    click(&mut ui, "Off");
    assert_eq!(input_status(&handle)["state"], "off");
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.status().revision, before.revision);
    press(&mut ui, Key::Escape);
    assert!(ui.query_by_label("Settings").is_none());
}

#[test]
fn keyboard_focus_does_not_open_an_input_until_activation() {
    let backend = Backend::default();
    backend.inventory().ids = vec![B, A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    press(&mut ui, Key::Tab);
    assert!(ui.get_by_label("Input device").is_focused());
    press(&mut ui, Key::Enter);
    ui.run();
    assert!(ui.get_by_label("Off").is_focused());
    for label in ["Microphone [fake:a]", "Microphone [fake:b]"] {
        press(&mut ui, Key::ArrowDown);
        ui.run();
        assert!(
            ui.get_by_label(label).is_focused(),
            "{label} should be focused"
        );
    }
    assert_eq!(backend.inventory().opens, Vec::<String>::new());
    press(&mut ui, Key::Space);
    ui.run();
    assert_eq!(backend.inventory().opens, [B]);
    assert!(ui.get_by_label("Input device").is_focused());
    assert!(!handle.status().transport.playing);
}

#[test]
fn channel_dropdown_routes_only_after_keyboard_selection() {
    let backend = Backend::default();
    backend.inventory().ids = vec![A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "input select", &[A]);
    let before = handle.status();
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    for _ in 0..3 {
        press(&mut ui, Key::Tab);
        ui.run();
    }
    assert!(ui.get_by_label("Input channel").is_focused());
    press(&mut ui, Key::Enter);
    ui.run();
    for label in ["Channel 1", "Channel 2"] {
        press(&mut ui, Key::ArrowDown);
        ui.run();
        assert!(ui.get_by_label(label).is_focused());
    }
    assert_eq!(handle.status().revision, before.revision);
    assert!(input_status(&handle)["tracks"][0]["channel"].is_null());
    press(&mut ui, Key::Enter);
    ui.run();
    assert_eq!(input_status(&handle)["tracks"][0]["channel"], 2);
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    assert_eq!(backend.inventory().opens, [A]);
    assert!(ui.get_by_label("Input channel").is_focused());
}

#[test]
fn assignment_edits_match_cli_undo_and_do_not_move_to_another_track() {
    let handle = session();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track input", &["t2", "2"]);
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    ui.get_by_label("Audio input is disabled.");
    click(&mut ui, "Track");
    click(&mut ui, "t2");
    assert_eq!(value(&ui, "Track"), "Track: t2");
    assert_eq!(value(&ui, "Input channel"), "Channel 2: unavailable");
    other_channel(&mut ui);
    edit_channel(&mut ui, "0");
    ui.get_by_label("invalid channel: expected an integer from 1 to 65535 or off.");
    assert_eq!(input_status(&handle)["tracks"][1]["channel"], 2);
    edit_channel(&mut ui, "65535");
    let status = input_status(&handle);
    assert_eq!(status["tracks"][1]["channel"], 65_535);
    assert_eq!(status["tracks"][1]["state"], "unavailable");
    assert_eq!(value(&ui, "Input channel"), "Channel 65535: unavailable");
    click(&mut ui, "Input channel");
    click(&mut ui, "Off");
    assert!(input_status(&handle)["tracks"][1]["channel"].is_null());
    execute(&handle, "undo", &[]);
    ui.run();
    assert_eq!(value(&ui, "Input channel"), "Channel 65535: unavailable");
    execute(&handle, "undo", &[]);
    ui.run();
    assert_eq!(value(&ui, "Input channel"), "Channel 2: unavailable");

    execute(&handle, "track move", &["t2", "3"]);
    ui.run();
    assert_eq!(value(&ui, "Track"), "Track: t3");
    assert_eq!(value(&ui, "Input channel"), "Channel 2: unavailable");
    execute(&handle, "undo", &[]);
    ui.run();

    click(&mut ui, "Track");
    press(&mut ui, Key::Tab);
    ui.run();
    assert!(ui.get_by_label("t2").is_focused());
    execute(&handle, "track remove", &["t2"]);
    press(&mut ui, Key::Enter);
    ui.run();
    assert_eq!(value(&ui, "Track"), "Choose track");
    assert!(ui.query_by_label("Input channel").is_none());
    click(&mut ui, "t2");
    other_channel(&mut ui);
    edit_channel(&mut ui, "1");
    let status = input_status(&handle);
    assert!(status["tracks"][0]["channel"].is_null());
    assert_eq!(status["tracks"][1]["track"], "t2");
    assert_eq!(status["tracks"][1]["channel"], 1);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
}

#[test]
fn stopped_settings_repaints_input_peaks_and_clears_them_on_loss() {
    let backend = Backend::default();
    backend.inventory().ids = vec![A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track input", &["t1", "2"]);
    execute(&handle, "input select", &[A]);
    let (lost, notice) = mpsc::channel();
    handle.subscribe(move |status| {
        if status.input.state == InputState::Lost {
            let _sent = lost.send(());
        }
    });
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    assert!(
        ui.output().viewport_output[&ViewportId::ROOT].repaint_delay <= Duration::from_millis(50),
        "active input should schedule a repaint without transport or UI activity"
    );
    ui.get_by_label("Input peak: silent");
    ui.get_by_label("Silent: simulated output");

    let (mut samples, errors) = backend.inventory().callbacks.take().unwrap();
    samples.f32(&[1.0, 0.5]);
    ui.run();
    ui.get_by_label("Input peak: -6.0 dBFS");
    samples.f32(&[1.0, 0.0]);
    ui.run();
    ui.get_by_label("Input peak: silent");
    samples.f32(&[1.0, 0.5]);
    ui.run();
    ui.get_by_label("Input peak: -6.0 dBFS");

    errors.report(InputFailure::Disconnected);
    notice.recv_timeout(Duration::from_secs(2)).unwrap();
    ui.run();
    ui.get_by_label("The input device disconnected.");
    assert_eq!(value(&ui, "Input channel"), "Channel 2: unavailable");
    ui.get_by_label("Input peak: unavailable");
    assert!(ui.query_by_label("Input peak: -6.0 dBFS").is_none());
    assert!(!handle.status().transport.playing);
    assert!(input_status(&handle)["tracks"][0]["peak_dbfs"].is_null());
    assert_eq!(backend.inventory().opens, [A]);
}

#[test]
fn hum_follows_the_clicked_or_keyboard_selected_note_track() {
    let backend = Backend::default();
    backend.inventory().ids = vec![A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track add", &["Kick", "--audio"]);
    execute(&handle, "track input", &["t1", "1"]);
    execute(&handle, "track input", &["t2", "2"]);
    let mut ui = frame(&handle);
    let hum = || handle.execute(Command::HumStatus.into()).result.unwrap();

    click(&mut ui, "Hum t2: Off");
    ui.get_by_label("Choose a microphone in Settings (Ctrl+,).");
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(hum()["mode"], "off");
    assert_eq!(backend.inventory().opens, Vec::<String>::new());

    execute(&handle, "input select", &[A]);
    press(&mut ui, Key::H);
    ui.get_by_label("Hum t1: Listening");
    assert_eq!(hum()["track"], "t1");

    click(&mut ui, "Hum t2: Off");
    ui.get_by_label("Hum t1: Off");
    ui.get_by_label("Hum t2: Listening");
    assert_eq!(hum()["track"], "t2");
    assert_eq!(hum()["channel"], 2);

    execute(&handle, "track input", &["t1", "off"]);
    click(&mut ui, "Hum t1: Off");
    ui.get_by_label("Assign an available input channel in Settings (Ctrl+,).");
    assert_eq!(hum()["track"], "t2");
    assert_eq!(hum()["mode"], "active");

    execute(&handle, "track input", &["t2", "off"]);
    ui.run();
    ui.get_by_label("Hum t2: Lost");
    execute(&handle, "track input", &["t2", "2"]);
    click(&mut ui, "Hum t2: Lost");
    ui.get_by_label("Hum t2: Listening");
    assert_eq!(hum()["mode"], "active");

    click(&mut ui, "Hum t2: Listening");
    ui.get_by_label("Hum t2: Off");
    assert_eq!(hum()["mode"], "off");

    execute(&handle, "track input", &["t1", "1"]);
    press(&mut ui, Key::Tab); // Tracks → Timeline
    ui.key_press(Key::ArrowUp);
    press(&mut ui, Key::H);
    assert_eq!(hum()["track"], "t1");
    assert_eq!(hum()["mode"], "active");
    press(&mut ui, Key::H);
    assert_eq!(hum()["mode"], "off");

    assert!(ui.query_by_label_contains("Hum t3:").is_none());
    let header = ui.get_by_label_contains("Bass").rect();
    let lane = pos2(header.right() + 30.0, header.center().y);
    for (delta, scale) in [(-100.0, 0.5), (100.0, 2.0)] {
        ui.hover_at(lane);
        ui.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, delta),
            modifiers: Modifiers::ALT,
            source: MouseWheelSource::Wheel,
            phase: egui::TouchPhase::Move,
        });
        ui.run_steps(2);
        let resized = ui.get_by_label_contains("Bass").rect();
        assert!((resized.height() - scale * header.height()).abs() < 0.01);
        for (label, mode) in [("Hum t2: Off", "active"), ("Hum t2: Listening", "off")] {
            let rect = ui.get_by_label(label).rect();
            assert!(resized.contains_rect(rect));
            assert!(ui.output().shapes.iter().any(|clipped| {
                if let Shape::Text(text) = &clipped.shape {
                    let ink = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                    text.galley.text() == "H"
                        && rect.intersect(clipped.clip_rect).contains_rect(ink)
                } else {
                    false
                }
            }));
            let point = rect.center();
            ui.hover_at(point);
            ui.drag_at(point);
            ui.step();
            ui.drop_at(point);
            ui.run_steps(2);
            assert_eq!(hum()["mode"], mode);
        }
    }

    ui.get_by_label_contains("Kick  audio").click();
    ui.run();
    press(&mut ui, Key::H);
    assert_eq!(hum()["mode"], "off");
}

#[test]
fn hum_settings_matches_the_session_during_a_take_without_opening_input() {
    let backend = Backend::default();
    backend.inventory().ids = vec![A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track input", &["t1", "2"]);
    execute(&handle, "record", &[]);
    let before = handle.status();
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    for _ in 0..3 {
        ui.step();
        ui.get_by_label("Hum to MIDI: Off");
        ui.get_by_label("Armed track: t1, channel 2");
        assert!(handle.status().recording);
    }
    assert!(ui.query_by_label("Enable Hum to MIDI").is_none());
    press(&mut ui, Key::Escape);
    ui.step();
    assert!(ui.query_by_label("Settings").is_none());
    assert!(handle.status().recording);
    let hum = handle.execute(Command::HumStatus.into()).result.unwrap();
    assert_eq!(hum["mode"], "off");
    assert!(hum["held_pitch"].is_null());
    execute(&handle, "stop", &[]);
    let after = handle.status();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.undo_depth, before.undo_depth);
    assert_eq!(backend.inventory().lists, 0);
    assert_eq!(backend.inventory().opens, Vec::<String>::new());
}

#[test]
fn opening_settings_keeps_diagnostics_collapsed() {
    let backend = Backend::default();
    backend.inventory().ids = vec![A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track input", &["t1", "2"]);
    execute(&handle, "input select", &[A]);
    let before = handle.status();
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    assert!(ui.query_by_label("44100 Hz").is_none());
    ui.get_by_label("Input peak: silent");
    click(&mut ui, "Details");
    ui.get_by_label("44100 Hz");
    assert_eq!(backend.inventory().lists, 0);
    assert_eq!(backend.inventory().opens, [A]);
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
}

fn value(ui: &Harness<'_>, label: &str) -> String {
    ui.get_by_label(label)
        .accesskit_node()
        .value()
        .expect("dropdown value")
}

fn other_channel(ui: &mut Harness<'_>) {
    click(ui, "Input channel");
    click(ui, "Other channel…");
    assert!(ui.get_by_label("Channel number").is_focused());
}

fn edit_channel(ui: &mut Harness<'_>, text: &str) {
    click(ui, "Channel number");
    ui.key_press_modifiers(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
    ui.event(Event::Text(text.into()));
    ui.run();
    click(ui, "Apply channel");
}
