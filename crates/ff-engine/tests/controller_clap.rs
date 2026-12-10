//! Komplete Kontrol parameter pages for live CLAP instruments.
#![forbid(unsafe_code)]

#[path = "support/no_input.rs"]
mod no_input;
#[path = "support/plugin.rs"]
mod plugin;

use std::{
    os::unix::net::UnixDatagram,
    sync::atomic::Ordering::{Acquire, Release},
    thread,
    time::{Duration, Instant},
};

use ff_clap::FIXTURE_STALL_PROCESS;
use ff_core::Command;
use ff_engine::{Controller, Session, SessionHandle};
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
    controls: Controls,
}

impl Keyboard {
    fn new(session: &SessionHandle) -> Self {
        let (device, peer) = UnixDatagram::pair().expect("connect a test keyboard");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set keyboard timeout");
        let keyboard = Self {
            _controller: Controller::start_with_device(session.clone(), MODEL, device),
            peer,
            controls: Controls::default(),
        };
        keyboard.send();
        keyboard
    }

    fn send(&self) {
        self.peer
            .send(&encode(MODEL, &self.controls))
            .expect("send a control report");
    }

    fn press(&mut self, button: Button) {
        self.controls.set_button(button, true);
        self.send();
        self.controls.set_button(button, false);
        self.send();
    }

    fn turn(&mut self, knob: u8, position: u16) {
        self.controls.set_knob(knob, position);
        self.send();
    }

    fn expect_frame(&self, frame: &screen::Frame) {
        let packets = screen::reports(MODEL, frame);
        let mut received = [0; 1024];
        let deadline = Instant::now() + TIMEOUT;
        let mut top_matches = false;
        loop {
            let received_result = self.peer.recv(&mut received);
            assert!(
                received_result.is_ok() && Instant::now() < deadline,
                "missing screen frame:\n{}",
                frame.to_ascii()
            );
            let packet = &received[..received_result.expect("received a report")];
            if top_matches && packet == packets[1] {
                return;
            }
            top_matches = packet == packets[0];
        }
    }
}

fn start() -> SessionHandle {
    let session = Session::start_with_input(None, false, no_input::NoInput)
        .expect("start a session with simulated audio output");
    execute(&session, "track add", &["Synth"]);
    execute(&session, "track plugin", &["t1", "ff.fixture"]);
    execute(&session, "track add", &["Other"]);
    session
}

fn page(name: &str, rows: &[(&str, &str, f32)]) -> screen::Frame {
    let labels = std::array::from_fn(|slot| {
        rows.get(slot)
            .map(|&(name, value, fraction)| screen::KnobLabel {
                name: name.into(),
                value: value.into(),
                fraction: Some(fraction),
            })
    });
    screen::page(name, 1, 1, &labels)
}

#[test]
fn the_selected_plugin_page_filters_and_orders_parameters() {
    if !plugin::in_fixture("the_selected_plugin_page_filters_and_orders_parameters") {
        return;
    }
    let session = start();
    let mut keyboard = Keyboard::new(&session);
    let ordinary = page("Fixture Synth", &[("Level", "1.00", 1.0)]);
    keyboard.expect_frame(&ordinary);

    keyboard.press(Button::Down);
    let init = ff_engine::KnobMap::new(ff_core::init_patch());
    let labels = std::array::from_fn(|slot| init.page(0).get(slot).map(ff_engine::Knob::label));
    keyboard.expect_frame(&screen::page("Other  init", 1, init.pages(), &labels));
    execute(&session, "track plugin", &["t1", "ff.fixture.gui"]);
    keyboard.press(Button::Up);
    let gui = page(
        "Fixture GUI Synth",
        &[("Gain", "128", 1.0), ("Level", "1.00", 1.0)],
    );
    keyboard.expect_frame(&gui);
    execute(&session, "undo", &[]);
    keyboard.expect_frame(&ordinary);
    execute(&session, "redo", &[]);
    keyboard.expect_frame(&gui);
}

#[test]
fn a_burst_displays_the_target_during_a_slow_set_and_undoes_as_one_gesture() {
    if !plugin::in_fixture(
        "a_burst_displays_the_target_during_a_slow_set_and_undoes_as_one_gesture",
    ) {
        return;
    }
    let session = start();
    execute(&session, "plugin param set", &["t1", "1", "0.5"]);
    let before = session.status();
    let mut keyboard = Keyboard::new(&session);
    keyboard.expect_frame(&page("Fixture Synth", &[("Level", "0.50", 0.5)]));

    FIXTURE_STALL_PROCESS.store(1, Release);
    let deadline = Instant::now() + TIMEOUT;
    while FIXTURE_STALL_PROCESS.load(Acquire) != 2 {
        assert!(Instant::now() < deadline, "audio did not pause");
        thread::sleep(Duration::from_millis(1));
    }
    for detent in 1..=10 {
        keyboard.turn(0, detent * 8);
    }
    keyboard.expect_frame(&screen::detail("Level", "0.6", Some(0.6)));
    FIXTURE_STALL_PROCESS.store(0, Release);
    keyboard.expect_frame(&screen::detail("Level", "0.60", Some(0.6)));

    let param = || execute(&session, "plugin param get", &["t1", "1"])["param"].clone();
    assert!((param()["value"].as_f64().unwrap() - 0.6).abs() < 1e-10);
    let after = session.status();
    assert_eq!(
        after.revision,
        before.revision + 2,
        "only the first and latest targets are sent"
    );
    assert_eq!(after.undo_depth, before.undo_depth + 1);
    execute(&session, "undo", &[]);
    keyboard.expect_frame(&screen::detail("Level", "0.50", Some(0.5)));
    assert_eq!(param()["value"], 0.5);
}

#[test]
fn keyboard_undo_waits_for_the_latest_target() {
    if !plugin::in_fixture("keyboard_undo_waits_for_the_latest_target") {
        return;
    }
    let session = start();
    let before = session.status();
    let mut keyboard = Keyboard::new(&session);
    keyboard.expect_frame(&page("Fixture Synth", &[("Level", "1.00", 1.0)]));

    FIXTURE_STALL_PROCESS.store(1, Release);
    let deadline = Instant::now() + TIMEOUT;
    while FIXTURE_STALL_PROCESS.load(Acquire) != 2 {
        assert!(Instant::now() < deadline, "audio did not pause");
        thread::sleep(Duration::from_millis(1));
    }
    keyboard.turn(0, 992);
    keyboard.turn(0, 984);
    keyboard.expect_frame(&screen::detail("Level", "0.98", Some(0.98)));
    keyboard.press(Button::Undo);
    FIXTURE_STALL_PROCESS.store(0, Release);

    // One undo must run after both targets, not between them.
    keyboard.expect_frame(&screen::detail("Level", "1.00", Some(1.0)));
    assert_eq!(session.status().revision, before.revision + 3);
    assert_eq!(session.status().undo_depth, before.undo_depth);
}

#[test]
fn a_stepped_knob_uses_integer_steps_and_the_screen_reports_a_closed_session() {
    if !plugin::in_fixture(
        "a_stepped_knob_uses_integer_steps_and_the_screen_reports_a_closed_session",
    ) {
        return;
    }
    let session = start();
    execute(&session, "track plugin", &["t1", "ff.fixture.gui"]);
    let mut keyboard = Keyboard::new(&session);
    keyboard.expect_frame(&page(
        "Fixture GUI Synth",
        &[("Gain", "128", 1.0), ("Level", "1.00", 1.0)],
    ));
    keyboard.turn(0, 992);
    keyboard.expect_frame(&screen::detail("Gain", "127", Some(127.0 / 128.0)));
    let gain = execute(&session, "plugin param get", &["t1", "0"]);
    assert_eq!(gain["param"]["value"], 127.0);

    execute(&session, "quit", &["--force"]);
    keyboard.turn(0, 984);
    keyboard.expect_frame(&screen::message(&["session_closed"]));
    keyboard.expect_frame(&page(
        "Fixture GUI Synth",
        &[("Gain", "127", 127.0 / 128.0), ("Level", "1.00", 1.0)],
    ));
}
