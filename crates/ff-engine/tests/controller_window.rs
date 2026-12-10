//! Window requests and headless fallback from a synthetic Komplete Kontrol.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{os::unix::net::UnixDatagram, sync::mpsc, time::Duration};

use ff_core::Command;
use ff_engine::{Controller, Session, UiKey, UiRequest, audio::AudioOptions};
use ff_kontrol::{Button, Controls, Level, encode, host_mode, models::Model, screen};

const MODEL: Model = Model::M32;
const TIMEOUT: Duration = Duration::from_secs(3);

fn send(peer: &UnixDatagram, controls: &Controls) {
    peer.send(&encode(MODEL, controls))
        .expect("send a control report");
}

fn press(peer: &UnixDatagram, controls: &mut Controls, button: Button) {
    controls.set_button(button, true);
    send(peer, controls);
    controls.set_button(button, false);
    send(peer, controls);
}

fn expect_report(peer: &UnixDatagram, expected: &[u8]) {
    let mut data = [0; 1024];
    let length = peer.recv(&mut data).expect("receive a HID report");
    assert_eq!(&data[..length], expected);
}

fn expect_frame(peer: &UnixDatagram, frame: &screen::Frame) {
    for packet in screen::reports(MODEL, frame) {
        expect_report(peer, &packet);
    }
}

#[test]
fn attached_window_gets_buttons_and_wakes_then_headless_controls_resume() {
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for name in ["Bass", "Lead"] {
        session
            .execute(Command::parse_text("track add", &[name]).unwrap().into())
            .result
            .unwrap();
    }
    let (device, peer) = UnixDatagram::pair().unwrap();
    peer.set_read_timeout(Some(TIMEOUT)).unwrap();
    let controller = Controller::start_with_device(session.clone(), MODEL, device);
    let mut controls = Controls::default();
    send(&peer, &controls);
    expect_report(&peer, &host_mode());
    expect_report(
        &peer,
        &controller::led_report(MODEL, true, &[(Button::Undo, Level::Dim)]),
    );
    let page = |name| controller::patch_page(name, Some(ff_core::init_patch()), 1);
    expect_frame(&peer, &page("Bass"));

    let (wake, wakes) = mpsc::channel();
    let requests = controller.link().attach(Box::new(move || {
        let _ = wake.send(());
    }));
    let track = String::from("t1");
    for (button, request) in [
        (
            Button::Browser,
            UiRequest::Browser {
                track: Some(track.clone()),
            },
        ),
        (
            Button::Quantize,
            UiRequest::Quantize {
                track: Some(track.clone()),
            },
        ),
        (Button::Up, UiRequest::Key(UiKey::Up)),
        (Button::Down, UiRequest::Key(UiKey::Down)),
        (Button::Left, UiRequest::Key(UiKey::Left)),
        (Button::Right, UiRequest::Key(UiKey::Right)),
        (Button::Press, UiRequest::Key(UiKey::Enter)),
        (Button::Plugin, UiRequest::PatchPanel { track }),
    ] {
        press(&peer, &mut controls, button);
        wakes.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(requests.try_recv().unwrap(), request);
        assert_eq!(session.status().armed.as_deref(), Some("t1"));
    }

    controls.set_encoder(1);
    send(&peer, &controls);
    expect_frame(&peer, &page("Lead"));
    assert_eq!(session.status().armed.as_deref(), Some("t2"));
    assert!(requests.try_recv().is_err());
    assert!(wakes.try_recv().is_err());

    drop(requests);
    press(&peer, &mut controls, Button::Up);
    expect_frame(&peer, &page("Bass"));
    assert_eq!(session.status().armed.as_deref(), Some("t1"));
    press(&peer, &mut controls, Button::Down);
    expect_frame(&peer, &page("Lead"));
    assert_eq!(session.status().armed.as_deref(), Some("t2"));
    for button in [Button::Browser, Button::Quantize] {
        press(&peer, &mut controls, button);
        expect_frame(&peer, &screen::message(&["Open the window"]));
        expect_frame(&peer, &page("Lead"));
    }
    assert!(wakes.try_recv().is_err());
}
