//! Transport buttons on a silent session with a synthetic HID device.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    io::ErrorKind,
    os::unix::net::UnixDatagram,
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Ticks};
use ff_engine::{Controller, Session, SessionHandle, Status, audio::AudioOptions};
use ff_kontrol::{Button, Controls, Level, encode, models::Model, screen};

use controller::led_report;

const MODEL: Model = Model::M32;
const TIMEOUT: Duration = Duration::from_secs(3);

struct Keyboard {
    _controller: Controller,
    session: SessionHandle,
    peer: UnixDatagram,
}

impl Keyboard {
    fn new() -> Self {
        let session = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .expect("start the silent clock");
        let (device, peer) = UnixDatagram::pair().expect("connect a fake keyboard");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set a report timeout");
        let controller = Controller::start_with_device(session.clone(), MODEL, device);
        let keyboard = Self {
            _controller: controller,
            session,
            peer,
        };
        // The first HID report establishes the decoder's baseline.
        keyboard.send(&[]);
        keyboard
    }

    fn send(&self, buttons: &[Button]) {
        let mut controls = Controls::default();
        for &button in buttons {
            controls.set_button(button, true);
        }
        self.peer
            .send(&encode(MODEL, &controls))
            .expect("send a button report");
    }

    fn press(&self, buttons: &[Button]) {
        self.send(buttons);
        self.send(&[]);
    }

    fn execute(&self, command: Command) {
        self.session
            .execute(command.into())
            .result
            .expect("execute a session command");
    }

    fn receive(&self) -> Vec<u8> {
        let mut data = [0; 1024];
        let length = self.peer.recv(&mut data).expect("receive a HID report");
        data[..length].to_vec()
    }

    fn expect_frame(&self, frame: &screen::Frame) {
        let packets = screen::reports(MODEL, frame);
        let deadline = Instant::now() + TIMEOUT;
        let first = loop {
            let packet = self.receive();
            if packet[0] == packets[0][0] {
                break packet;
            }
            assert!(Instant::now() < deadline, "missing the screen frame");
        };
        assert_eq!(first, packets[0]);
        assert_eq!(self.receive(), packets[1]);
    }

    fn expect_leds(&self, changes: &[(Button, Level)]) {
        assert_eq!(self.receive(), led_report(MODEL, changes));
    }

    fn expect_no_reports(&self) {
        self.peer
            .set_read_timeout(Some(Duration::from_millis(250)))
            .expect("observe more than two status polls");
        let error = self
            .peer
            .recv(&mut [0])
            .expect_err("reports repeat without a change");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        self.peer
            .set_read_timeout(Some(TIMEOUT))
            .expect("restore the report timeout");
    }

    fn wait_for(&self, predicate: impl Fn(&Status) -> bool) -> Status {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let status = self.session.status();
            if predicate(&status) {
                return status;
            }
            assert!(Instant::now() < deadline, "unexpected status: {status:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn page(title: &str) -> screen::Frame {
    let mut frame = screen::page(title, 1, 1, &std::array::from_fn(|_| None));
    frame.text(0, 7, "No knobs", 1);
    frame
}

#[test]
fn play_starts_and_pauses_on_press() {
    let keyboard = Keyboard::new();
    keyboard.expect_frame(&page(""));
    keyboard.send(&[Button::Play]);
    keyboard.expect_leds(&[(Button::Play, Level::Bright)]);
    assert!(keyboard.session.status().transport.playing);
    keyboard.send(&[]);
    keyboard.send(&[Button::Play]);
    keyboard.expect_leds(&[]);
    assert!(!keyboard.session.status().transport.playing);
}

#[test]
fn shifted_play_restarts_and_two_stops_return_to_zero() {
    let keyboard = Keyboard::new();
    let middle = Ticks::try_from(32.0).unwrap();
    keyboard.execute(Command::Seek { beat: middle });
    keyboard.press(&[Button::Shift, Button::Play]);
    let playing = keyboard.wait_for(|status| status.transport.playing);
    assert!((0.0..8.0).contains(&playing.transport.position));

    keyboard.press(&[Button::Stop]);
    let paused = keyboard.wait_for(|status| !status.transport.playing);
    assert!(paused.transport.position > 0.0);
    keyboard.press(&[Button::Stop]);
    keyboard.wait_for(|status| status.transport.position.to_bits() == 0);

    keyboard.execute(Command::LoopSet {
        start: Ticks::try_from(8.0).unwrap(),
        end: Ticks::try_from(64.0).unwrap(),
    });
    keyboard.execute(Command::LoopOn);
    keyboard.execute(Command::Seek { beat: middle });
    keyboard.press(&[Button::Shift, Button::Play]);
    let playing = keyboard.wait_for(|status| status.transport.playing);
    assert!((8.0..16.0).contains(&playing.transport.position));
}

#[test]
fn loop_is_undoable_and_metro_toggles_the_click() {
    let keyboard = Keyboard::new();
    keyboard.expect_frame(&page(""));
    let loop_on = [(Button::Loop, Level::Bright), (Button::Undo, Level::Dim)];
    keyboard.press(&[Button::Loop]);
    keyboard.expect_leds(&loop_on);
    let on = keyboard.session.status();
    assert!(on.transport.loop_region.on);
    assert_eq!(on.undo_depth, 1);
    keyboard.press(&[Button::Loop]);
    keyboard.expect_leds(&[(Button::Undo, Level::Dim)]);
    let off = keyboard.session.status();
    assert!(!off.transport.loop_region.on);
    assert_eq!(off.undo_depth, 2);
    keyboard.execute(Command::Undo);
    keyboard.expect_leds(&loop_on);
    assert!(keyboard.session.status().transport.loop_region.on);
    keyboard.execute(Command::Undo);
    keyboard.expect_leds(&[]);
    assert!(!keyboard.session.status().transport.loop_region.on);

    keyboard.press(&[Button::Metro]);
    keyboard.expect_leds(&[(Button::Metro, Level::Bright)]);
    assert!(keyboard.session.status().click);
    keyboard.press(&[Button::Metro]);
    keyboard.expect_leds(&[]);
    let status = keyboard.session.status();
    assert!(!status.click);
    assert_eq!(status.undo_depth, 0);
}

#[test]
fn undo_and_shifted_undo_restore_a_volume_edit() {
    let keyboard = Keyboard::new();
    keyboard.execute(Command::parse_text("track add", &["Bass"]).unwrap());
    let track = "t1";
    let volume = || {
        keyboard
            .session
            .snapshot()
            .track(track)
            .unwrap()
            .volume_db()
            .to_bits()
    };
    let original = volume();
    let edited = -12.0_f64;
    keyboard.execute(Command::TrackVolume {
        track: track.into(),
        db: edited,
    });
    assert_eq!(volume(), edited.to_bits());
    keyboard.press(&[Button::Undo]);
    keyboard.wait_for(|s| s.redo_depth == 1);
    assert_eq!(volume(), original);
    keyboard.press(&[Button::Shift, Button::Undo]);
    keyboard.wait_for(|s| s.redo_depth == 0);
    assert_eq!(volume(), edited.to_bits());
}

#[test]
fn refused_buttons_show_a_message_then_restore_the_page() {
    let keyboard = Keyboard::new();
    let page = page("");
    keyboard.expect_frame(&page);
    let before = keyboard.session.status();
    let started = Instant::now();
    keyboard.press(&[Button::Rec]);
    keyboard.expect_frame(&screen::message(&["Arm a note track"]));
    keyboard.expect_frame(&page);
    assert!(started.elapsed() >= Duration::from_secs(1));
    keyboard.press(&[Button::Undo]);
    keyboard.expect_frame(&screen::message(&["Nothing to undo"]));
    keyboard.press(&[Button::Shift, Button::Undo]);
    keyboard.expect_frame(&screen::message(&["Nothing to redo"]));
    assert_eq!(keyboard.session.status(), before);
}

#[test]
fn leds_follow_play_from_another_caller_and_do_not_repeat() {
    let keyboard = Keyboard::new();
    keyboard.expect_frame(&page(""));
    keyboard.execute(Command::Play);
    keyboard.expect_leds(&[(Button::Play, Level::Bright)]);
    keyboard.expect_no_reports();
    keyboard.execute(Command::Stop);
    keyboard.expect_leds(&[]);
}

#[test]
fn rec_lights_until_stop_and_unsupported_buttons_stay_off() {
    let keyboard = Keyboard::new();
    keyboard.expect_frame(&page(""));
    let before = keyboard.session.status();
    keyboard.press(&[Button::Scale, Button::Arp, Button::Ideas]);
    keyboard.send(&[
        Button::Shift,
        Button::Scale,
        Button::Arp,
        Button::Ideas,
        Button::Quantize,
    ]);
    keyboard.expect_leds(&[(Button::Shift, Level::Bright)]);
    keyboard.send(&[]);
    keyboard.expect_leds(&[]);
    keyboard.expect_no_reports();
    assert_eq!(keyboard.session.status(), before);

    keyboard.execute(Command::parse_text("track add", &["Bass"]).unwrap());
    keyboard.expect_leds(&[(Button::Undo, Level::Dim)]);
    keyboard.expect_frame(&page("Bass"));
    keyboard.press(&[Button::Rec]);
    keyboard.expect_leds(&[
        (Button::Undo, Level::Dim),
        (Button::Rec, Level::Bright),
        (Button::Play, Level::Bright),
    ]);
    assert!(keyboard.session.status().recording);
    keyboard.press(&[Button::Stop]);
    keyboard.expect_leds(&[(Button::Undo, Level::Dim)]);
    assert!(!keyboard.session.status().recording);
}
