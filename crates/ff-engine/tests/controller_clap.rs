//! Komplete Kontrol parameter pages for live CLAP instruments.
#![forbid(unsafe_code)]

#[path = "support/no_input.rs"]
mod no_input;
#[path = "support/plugin.rs"]
mod plugin;

use std::{
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};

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

    fn expect_frame(&self, frame: &screen::Frame) {
        let packets = screen::reports(MODEL, frame);
        let mut received = [0; 1024];
        let deadline = Instant::now() + TIMEOUT;
        let mut top_matches = false;
        while Instant::now() < deadline {
            let Ok(length) = self.peer.recv(&mut received) else {
                break;
            };
            let packet = &received[..length];
            if top_matches && packet == packets[1] {
                return;
            }
            top_matches = packet == packets[0];
        }
        panic!("missing screen frame:\n{}", frame.to_ascii());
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
