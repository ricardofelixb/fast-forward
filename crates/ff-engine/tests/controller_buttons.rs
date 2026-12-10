//! Transport buttons on a silent session with a synthetic HID device.
#![forbid(unsafe_code)]

use std::{
    os::unix::net::UnixDatagram,
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Ticks};
use ff_engine::{Controller, Session, SessionHandle, Status, audio::AudioOptions};
use ff_kontrol::{Button, Controls, encode, models::Model, screen};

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

#[test]
fn play_starts_and_pauses_on_press() {
    let keyboard = Keyboard::new();
    keyboard.send(&[Button::Play]);
    keyboard.wait_for(|status| status.transport.playing);
    keyboard.send(&[]);
    keyboard.send(&[Button::Play]);
    keyboard.wait_for(|status| !status.transport.playing);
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
    keyboard.press(&[Button::Loop]);
    assert_eq!(
        keyboard.wait_for(|s| s.transport.loop_region.on).undo_depth,
        1
    );
    keyboard.press(&[Button::Loop]);
    assert_eq!(
        keyboard
            .wait_for(|s| !s.transport.loop_region.on)
            .undo_depth,
        2
    );
    keyboard.execute(Command::Undo);
    assert!(keyboard.session.status().transport.loop_region.on);
    keyboard.execute(Command::Undo);
    assert!(!keyboard.session.status().transport.loop_region.on);

    keyboard.press(&[Button::Metro]);
    keyboard.wait_for(|s| s.click);
    keyboard.press(&[Button::Metro]);
    assert_eq!(keyboard.wait_for(|s| !s.click).undo_depth, 0);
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
    let mut page = screen::page("", 1, 1, &std::array::from_fn(|_| None));
    page.text(0, 7, "No knobs", 1);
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
