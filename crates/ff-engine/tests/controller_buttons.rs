//! Transport buttons on a silent session with a synthetic HID device.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    io::ErrorKind,
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};

use ff_core::{Command, Ticks};
use ff_engine::{Controller, Session, SessionHandle, audio::AudioOptions};
use ff_kontrol::{Button, Controls, Level, encode, host_mode, models::Model, screen};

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
        assert_eq!(keyboard.receive(), host_mode());
        keyboard.expect_leds(&[]);
        keyboard.expect_frame(&page(""));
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
        assert_eq!(
            self.receive(),
            led_report(MODEL, self.session.status().armed.is_some(), changes)
        );
    }

    fn expect_no_reports(&self) {
        self.peer
            .set_read_timeout(Some(Duration::from_millis(250)))
            .expect("observe more than two status polls");
        let error = self
            .peer
            .recv(&mut [0])
            .expect_err("expected no HID output");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        self.peer
            .set_read_timeout(Some(TIMEOUT))
            .expect("restore the report timeout");
    }
}

fn page(title: &str) -> screen::Frame {
    controller::patch_page(title, (!title.is_empty()).then(ff_core::init_patch), 1)
}

#[test]
fn play_starts_and_pauses_on_press() {
    let keyboard = Keyboard::new();
    keyboard.send(&[Button::Play]);
    keyboard.expect_leds(&[(Button::Play, Level::Bright)]);
    assert!(keyboard.session.status().transport.playing);
    keyboard.send(&[Button::Play]);
    keyboard.send(&[]);
    keyboard.expect_no_reports();
    assert!(keyboard.session.status().transport.playing);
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
    keyboard.expect_leds(&[
        (Button::Shift, Level::Bright),
        (Button::Play, Level::Bright),
    ]);
    keyboard.expect_leds(&[(Button::Play, Level::Bright)]);
    assert!((0.0..8.0).contains(&keyboard.session.status().transport.position));

    keyboard.press(&[Button::Stop]);
    keyboard.expect_leds(&[]);
    let paused = keyboard.session.status().transport;
    assert!(!paused.playing);
    assert!(paused.position > 0.0);
    keyboard.press(&[Button::Stop]);
    keyboard.expect_no_reports();
    assert_eq!(keyboard.session.status().transport.position.to_bits(), 0);

    keyboard.execute(Command::LoopSet {
        start: Ticks::try_from(8.0).unwrap(),
        end: Ticks::try_from(64.0).unwrap(),
    });
    let undo = (Button::Undo, Level::Dim);
    let looping = (Button::Loop, Level::Bright);
    keyboard.expect_leds(&[undo]);
    keyboard.execute(Command::LoopOn);
    keyboard.expect_leds(&[undo, looping]);
    keyboard.execute(Command::Seek { beat: middle });
    keyboard.send(&[Button::Shift, Button::Play]);
    keyboard.expect_leds(&[
        undo,
        looping,
        (Button::Shift, Level::Bright),
        (Button::Play, Level::Bright),
    ]);
    assert!((8.0..16.0).contains(&keyboard.session.status().transport.position));
}

#[test]
fn loop_is_undoable_and_metro_toggles_the_click() {
    let keyboard = Keyboard::new();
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
    let undo = (Button::Undo, Level::Dim);
    keyboard.expect_leds(&[undo]);
    keyboard.expect_frame(&page("Bass"));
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
    keyboard.expect_no_reports();
    assert_eq!(volume(), original);
    keyboard.press(&[Button::Shift, Button::Undo]);
    keyboard.expect_leds(&[undo, (Button::Shift, Level::Bright)]);
    keyboard.expect_leds(&[undo]);
    assert_eq!(volume(), edited.to_bits());
}

#[test]
fn refused_buttons_show_a_message_then_restore_the_page() {
    let keyboard = Keyboard::new();
    let before = keyboard.session.status();
    let started = Instant::now();
    keyboard.press(&[Button::Rec]);
    keyboard.expect_frame(&screen::message(&["Arm a note track"]));
    keyboard.expect_frame(&page(""));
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
    // Allow scheduling slack over the 100 ms poll, but not a slower refresh cycle.
    keyboard
        .peer
        .set_read_timeout(Some(Duration::from_millis(250)))
        .unwrap();
    keyboard.execute(Command::Play);
    keyboard.expect_leds(&[(Button::Play, Level::Bright)]);
    keyboard.expect_no_reports();
    keyboard.execute(Command::Stop);
    keyboard.expect_leds(&[]);
}

#[test]
fn shifted_rec_toggles_count_in_and_shows_the_setting() {
    let keyboard = Keyboard::new();
    keyboard.press(&[Button::Shift, Button::Rec]);
    keyboard.expect_frame(&screen::message(&["Count-in on"]));
    assert!(keyboard.session.status().count_in);
    assert!(!keyboard.session.status().recording);
    keyboard.expect_frame(&page(""));
    keyboard.press(&[Button::Shift, Button::Rec]);
    keyboard.expect_frame(&screen::message(&["Count-in off"]));
    assert!(!keyboard.session.status().count_in);
}

#[test]
fn rec_flashes_on_each_count_in_beat_then_stays_bright_during_the_take() {
    let keyboard = Keyboard::new();
    keyboard.execute(Command::parse_text("track add", &["Bass"]).unwrap());
    let undo = (Button::Undo, Level::Dim);
    keyboard.expect_leds(&[undo]);
    keyboard.expect_frame(&page("Bass"));
    keyboard.execute(Command::parse_text("count-in on", &[]).unwrap());
    keyboard.press(&[Button::Rec]);
    let rec = (Button::Rec, Level::Bright);
    for _ in 0..4 {
        keyboard.expect_leds(&[undo, rec]);
        keyboard.expect_leds(&[undo]);
    }
    keyboard.expect_leds(&[undo, rec, (Button::Play, Level::Bright)]);
    keyboard.press(&[Button::Stop]);
    keyboard.expect_leds(&[undo]);
}

#[test]
fn rec_lights_until_stop_and_unsupported_buttons_stay_off() {
    let keyboard = Keyboard::new();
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
