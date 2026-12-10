//! Transport buttons on a silent session with a synthetic HID device.
#![forbid(unsafe_code)]

use std::{
    os::unix::net::UnixDatagram,
    thread,
    time::{Duration, Instant},
};

use ff_engine::{Controller, Session, SessionHandle, Status, audio::AudioOptions};
use ff_kontrol::{Button, Controls, encode, models::Model};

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
