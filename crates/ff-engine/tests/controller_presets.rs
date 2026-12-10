//! PRESET buttons on a simulated Komplete Kontrol keyboard.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};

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
}

impl Keyboard {
    fn new(session: &SessionHandle) -> Self {
        let (device, peer) = UnixDatagram::pair().expect("connect a test keyboard");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set keyboard timeout");
        let keyboard = Self {
            _controller: Controller::start_with_device(session.clone(), MODEL, device),
            peer,
        };
        keyboard.send(None);
        keyboard
    }

    fn send(&self, button: Option<Button>) {
        let mut controls = Controls::default();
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
    keyboard.expect_reports(&[controller::led_report(MODEL, &[])]);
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
    keyboard.press(Button::PresetUp);
    keyboard.expect_reports(&[controller::led_report(
        MODEL,
        &[
            (Button::Undo, Dim),
            (Button::PresetUp, Dim),
            (Button::PresetDown, Dim),
        ],
    )]);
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
