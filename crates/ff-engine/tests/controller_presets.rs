//! PRESET buttons on a simulated Komplete Kontrol keyboard.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;
#[path = "support/no_input.rs"]
mod no_input;
#[path = "support/plugin.rs"]
mod plugin;

use std::{
    os::unix::net::UnixDatagram,
    sync::atomic::Ordering::{Acquire, Release},
    time::{Duration, Instant},
};

use ff_clap::FIXTURE_STALL_PROCESS;
use ff_core::Command;
use ff_engine::{Controller, Session, SessionHandle, audio::AudioOptions};
use ff_kontrol::{Button, Controls, encode, models::Model, screen};
use serde_json::Value;

const MODEL: Model = Model::M32;
const TIMEOUT: Duration = Duration::from_secs(3);

fn execute(session: &SessionHandle, name: &str, args: &[&str]) -> Value {
    let command = Command::parse_text(name, args).expect("valid test command");
    session.execute(command.into()).result.expect("run command")
}

struct Keyboard {
    _controller: Controller,
    peer: UnixDatagram,
    knob: std::cell::Cell<u16>,
}

impl Keyboard {
    fn new(session: &SessionHandle) -> Self {
        let (device, peer) = UnixDatagram::pair().expect("connect a test keyboard");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set keyboard timeout");
        let keyboard = Self {
            _controller: Controller::start_with_device(session.clone(), MODEL, device),
            peer,
            knob: std::cell::Cell::new(0),
        };
        keyboard.send(None);
        keyboard
    }

    fn send(&self, button: Option<Button>) {
        let mut controls = Controls::default();
        controls.set_knob(0, self.knob.get());
        if let Some(button) = button {
            controls.set_button(button, true);
        }
        self.peer
            .send(&encode(MODEL, &controls))
            .expect("send a control report");
    }

    fn press(&self, button: Button) {
        self.send(Some(button));
        self.send(None);
    }

    fn turn(&self, position: u16) {
        self.knob.set(position);
        self.send(None);
    }

    fn expect_reports(&self, reports: &[Vec<u8>]) {
        let deadline = Instant::now() + TIMEOUT;
        let mut received = [0; 1024];
        let mut matched = 0;
        loop {
            let length = self.peer.recv(&mut received).expect("missing HID report");
            let packet = &received[..length];
            if packet == reports[matched] {
                matched += 1;
                if matched == reports.len() {
                    return;
                }
            } else {
                matched = usize::from(packet == reports[0]);
            }
            assert!(Instant::now() < deadline, "missing HID report");
        }
    }

    fn expect_frame(&self, frame: &screen::Frame) {
        self.expect_reports(&screen::reports(MODEL, frame));
    }
}

#[test]
fn preset_buttons_step_same_kind_in_catalog_order_and_undo_one_press() {
    use ff_kontrol::Level::Dim;

    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("start a silent session");
    let keyboard = Keyboard::new(&session);
    keyboard.expect_reports(&[controller::led_report(MODEL, false, &[])]);
    execute(&session, "track add", &["Bass", "--patch", "factory:init"]);
    execute(&session, "track add", &["Kit", "--patch", "factory:drums"]);
    execute(&session, "kit new", &["alt-kit", "--from", "factory:drums"]);
    for name in ["z-first", "a-last"] {
        execute(&session, "patch new", &[name, "--from", "factory:init"]);
    }

    let before = session.status().undo_depth;
    let patch = |track| {
        session
            .snapshot()
            .track(track)
            .unwrap()
            .patch()
            .map(str::to_owned)
    };
    let expect_patch = |name| {
        let project = session.snapshot();
        keyboard.expect_frame(&controller::patch_page("Bass", project.patch(name).ok(), 1));
        assert_eq!(patch("t1").as_deref(), Some(name));
    };
    keyboard.expect_reports(&[controller::led_report(MODEL, true, &[(Button::Undo, Dim)])]);
    expect_patch("factory:init");
    keyboard.press(Button::PresetUp);
    expect_patch("factory:pad");
    assert_eq!(session.status().undo_depth, before + 1);
    keyboard.press(Button::PresetDown);
    expect_patch("factory:init");
    keyboard.press(Button::PresetDown);
    expect_patch("a-last");
    keyboard.press(Button::PresetUp);
    expect_patch("factory:init");
    assert_eq!(session.status().undo_depth, before + 4);
    execute(&session, "undo", &[]);
    expect_patch("a-last");

    keyboard.press(Button::Down);
    keyboard.press(Button::PresetUp);
    let deadline = Instant::now() + TIMEOUT;
    while patch("t2").as_deref() != Some("alt-kit") {
        assert!(
            Instant::now() < deadline,
            "the kit did not step to the next kit"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(session.status().undo_depth, before + 4);
    execute(&session, "undo", &[]);
    assert_eq!(patch("t2").as_deref(), Some("factory:drums"));
}

#[test]
fn preset_buttons_load_clap_presets_in_list_order() {
    if !plugin::in_fixture("preset_buttons_load_clap_presets_in_list_order") {
        return;
    }
    let session = Session::start_with_input(None, false, no_input::NoInput)
        .expect("start a session with simulated audio output");
    execute(&session, "track add", &["Synth"]);
    execute(&session, "track plugin", &["t1", "ff.fixture"]);
    let keyboard = Keyboard::new(&session);
    let page = |value: &str, fraction| {
        let level = screen::KnobLabel {
            name: "Level".into(),
            value: value.into(),
            fraction: Some(fraction),
        };
        let mut labels = std::array::from_fn(|_| None);
        labels[0] = Some(level);
        screen::page("Fixture Synth", 1, 1, &labels)
    };
    keyboard.expect_frame(&page("1.00", 1.0));

    keyboard.press(Button::PresetUp);
    keyboard.expect_frame(&screen::message(&["Indexing presets…"]));
    let listed = execute(&session, "plugin preset list", &["t1"]);
    let names: Vec<_> = listed["presets"]
        .as_array()
        .expect("preset list")
        .iter()
        .map(|preset| preset["name"].as_str().expect("preset name"))
        .collect();
    assert_eq!(names, ["Loud", "Quiet"]);

    let before = session.status().undo_depth;
    let level =
        || execute(&session, "plugin param get", &["t1", "Level"])["param"]["value"].clone();
    for (button, name, value, fraction) in [
        (Button::PresetUp, "Loud", "1.00", 1.0),
        (Button::PresetUp, "Quiet", "0.25", 0.25),
        (Button::PresetDown, "Loud", "1.00", 1.0),
    ] {
        keyboard.press(button);
        keyboard.expect_frame(&screen::message(&[name, "Dynamics"]));
        assert_eq!(level(), f64::from(fraction));
        keyboard.expect_frame(&page(value, fraction));
    }
    assert_eq!(session.status().undo_depth, before + 3);

    execute(&session, "track plugin", &["t1", "ff.fixture.gui"]);
    // Wait for the index so the press finds the plugin's empty preset list.
    assert_eq!(
        execute(&session, "plugin preset list", &["t1"])["presets"],
        serde_json::json!([])
    );
    keyboard.press(Button::PresetUp);
    keyboard.expect_frame(&screen::message(&["No presets"]));
}

#[test]
fn preset_leds_turn_off_for_a_clap_track_without_presets() {
    use ff_kontrol::Level::Dim;

    if !plugin::in_fixture("preset_leds_turn_off_for_a_clap_track_without_presets") {
        return;
    }
    let session = Session::start_with_input(None, false, no_input::NoInput)
        .expect("start a session with simulated audio output");
    execute(&session, "track add", &["Synth"]);
    execute(&session, "track plugin", &["t1", "ff.fixture"]);
    let keyboard = Keyboard::new(&session);
    let undo = [(Button::Undo, Dim)];
    keyboard.expect_reports(&[controller::led_report(MODEL, true, &undo)]);

    execute(&session, "track plugin", &["t1", "ff.fixture.gui"]);
    assert_eq!(
        execute(&session, "plugin preset list", &["t1"])["presets"],
        serde_json::json!([])
    );
    keyboard.expect_reports(&[controller::led_report(MODEL, false, &undo)]);
}

struct PausedAudio;

impl PausedAudio {
    fn pause() -> Self {
        FIXTURE_STALL_PROCESS.store(1, Release);
        let paused = Self;
        let deadline = Instant::now() + TIMEOUT;
        while FIXTURE_STALL_PROCESS.load(Acquire) != 2 {
            assert!(Instant::now() < deadline, "audio did not pause");
            std::thread::sleep(Duration::from_millis(1));
        }
        paused
    }
}

impl Drop for PausedAudio {
    fn drop(&mut self) {
        FIXTURE_STALL_PROCESS.store(0, Release);
    }
}

#[test]
fn presses_during_a_clap_edit_move_the_queued_preset() {
    if !plugin::in_fixture("presses_during_a_clap_edit_move_the_queued_preset") {
        return;
    }
    let session = Session::start_with_input(None, false, no_input::NoInput)
        .expect("start a session with simulated audio output");
    execute(&session, "track add", &["Synth"]);
    execute(&session, "track plugin", &["t1", "ff.fixture"]);
    execute(&session, "plugin param set", &["t1", "Level", "0.5"]);
    execute(&session, "plugin preset list", &["t1"]);
    let keyboard = Keyboard::new(&session);
    let before = session.status().undo_depth;

    let paused = PausedAudio::pause();
    keyboard.turn(8);
    keyboard.expect_frame(&screen::detail("Level", "0.51", Some(0.51)));
    // Loud is queued behind the slow set, replaced by Quiet, then by Loud again.
    for _ in 0..3 {
        keyboard.press(Button::PresetUp);
    }
    std::thread::sleep(Duration::from_millis(50));
    drop(paused);
    keyboard.expect_frame(&screen::message(&["Loud", "Dynamics"]));
    assert_eq!(session.status().undo_depth, before + 2);
    let level =
        || execute(&session, "plugin param get", &["t1", "Level"])["param"]["value"].clone();
    assert_eq!(level(), 1.0);

    keyboard.press(Button::PresetUp);
    keyboard.expect_frame(&screen::message(&["Quiet", "Dynamics"]));
    assert_eq!(session.status().undo_depth, before + 3);
    assert_eq!(level(), 0.25);
}

#[test]
fn turning_after_a_pending_preset_uses_its_new_value() {
    if !plugin::in_fixture("turning_after_a_pending_preset_uses_its_new_value") {
        return;
    }
    let session = Session::start_with_input(None, false, no_input::NoInput)
        .expect("start a session with simulated audio output");
    execute(&session, "track add", &["Synth"]);
    execute(&session, "track plugin", &["t1", "ff.fixture"]);
    execute(&session, "plugin param set", &["t1", "Level", "0.5"]);
    execute(&session, "plugin preset list", &["t1"]);
    let keyboard = Keyboard::new(&session);
    let before = session.status().undo_depth;

    // Keep Loud pending while the next detent arrives.
    let paused = PausedAudio::pause();
    keyboard.turn(8);
    keyboard.expect_frame(&screen::detail("Level", "0.51", Some(0.51)));
    keyboard.press(Button::PresetUp);
    keyboard.turn(0);
    std::thread::sleep(Duration::from_millis(100));
    drop(paused);

    keyboard.expect_frame(&screen::message(&["Loud", "Dynamics"]));
    let deadline = Instant::now() + TIMEOUT;
    while session.status().undo_depth < before + 3 {
        assert!(Instant::now() < deadline, "the last turn did not commit");
        std::thread::sleep(Duration::from_millis(5));
    }
    let level =
        || execute(&session, "plugin param get", &["t1", "Level"])["param"]["value"].clone();
    assert_eq!(level(), 0.99);
    execute(&session, "undo", &[]);
    assert_eq!(level(), 1.0);
}
