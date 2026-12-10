//! Exercise the controller thread without a keyboard or audio device.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    fs,
    io::ErrorKind,
    os::unix::{fs::PermissionsExt, net::UnixDatagram},
    path::{Path, PathBuf},
    process::Command as Process,
    thread,
    time::{Duration, Instant},
};

use ff_core::Command;
use ff_engine::{
    Controller, ControllerOptions, ControllerState, Session, SessionHandle, audio::AudioOptions,
};
use ff_kontrol::{
    Button, Controls, Leds, Level, encode, host_mode, midi_mode, models::Model, report, screen,
};

const MODEL: Model = Model::M32;
const TIMEOUT: Duration = Duration::from_secs(3);

fn silent_session() -> SessionHandle {
    Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("the silent clock starts")
}

fn receive(peer: &UnixDatagram, expected: &[u8]) {
    let mut data = [0; 1024];
    let length = peer
        .recv(&mut data)
        .expect("controller writes a HID report");
    assert_eq!(&data[..length], expected);
}

fn receive_page(peer: &UnixDatagram, title: &str) {
    let mut frame = screen::page(title, 1, 1, &std::array::from_fn(|_| None));
    frame.text(0, 7, "No knobs", 1);
    for report in screen::reports(MODEL, &frame) {
        receive(peer, &report);
    }
}

fn wait_for(session: &SessionHandle, state: ControllerState) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let status = session.status().controller;
        if status.state == state {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected {state:?}, got {status:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn fake_sysfs(options: &ControllerOptions) -> PathBuf {
    let device = options.sys_root.join("class/hidraw/hidraw0/device");
    fs::create_dir_all(&device).expect("create a fake sysfs node");
    fs::write(
        device.join("uevent"),
        "HID_ID=0003:000017CC:00001860\nHID_NAME=Native Instruments KOMPLETE KONTROL M32\n",
    )
    .expect("write the M32 uevent");
    fs::create_dir_all(&options.dev_root).expect("create a fake device root");
    options.dev_root.join("hidraw0")
}

fn fake_roots(root: &Path) -> ControllerOptions {
    ControllerOptions {
        sys_root: root.join("sys"),
        dev_root: root.join("dev"),
    }
}

#[test]
fn sends_the_armed_track_page_and_restores_the_keyboard_on_drop() {
    let session = silent_session();
    for name in ["Bass", "Keys"] {
        let add = Command::parse_text("track add", &[name]).unwrap();
        session.execute(add.into()).result.unwrap();
    }
    let (device, peer) = UnixDatagram::pair().unwrap();
    peer.set_read_timeout(Some(TIMEOUT)).unwrap();
    let controller = Controller::start_with_device(session.clone(), MODEL, device);
    let before = session.status();
    assert_eq!(before.controller.state, ControllerState::Connected);
    assert_eq!(before.controller.model.as_deref(), Some("M32"));
    assert_eq!(before.controller.verified, Some(true));
    receive(&peer, &host_mode());
    receive(
        &peer,
        &controller::led_report(MODEL, &[(Button::Undo, Level::Dim)]),
    );
    receive_page(&peer, "Bass");

    // A synthetic idle report until e17s14 records the hardware fixture.
    peer.send(&encode(MODEL, &Controls::default())).unwrap();
    peer.set_read_timeout(Some(Duration::from_millis(250)))
        .unwrap();
    assert_eq!(
        peer.recv(&mut [0]).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(session.status(), before);

    session
        .execute(Command::TrackArm { track: "t2".into() }.into())
        .result
        .unwrap();
    peer.set_read_timeout(Some(TIMEOUT)).unwrap();
    receive_page(&peer, "Keys");
    drop(controller);
    receive(&peer, &midi_mode());
    receive(&peer, &report(MODEL, &Leds::default()));
    for report in screen::reports(MODEL, &screen::Frame::default()) {
        receive(&peer, &report);
    }
    assert_eq!(session.status().controller.state, ControllerState::Disabled);
}

#[test]
fn report_eof_returns_to_absent() {
    let session = silent_session();
    let (device, peer) = UnixDatagram::pair().unwrap();
    let _controller = Controller::start_with_device(session.clone(), MODEL, device);
    assert_eq!(
        session.status().controller.state,
        ControllerState::Connected
    );
    peer.send(&encode(MODEL, &Controls::default())).unwrap();
    // Datagram sockets do not signal EOF on peer close. Send a zero-byte read first.
    peer.send(&[]).unwrap();
    drop(peer);
    wait_for(&session, ControllerState::Absent);
    assert!(session.status().controller.model.is_none());
}

#[test]
fn discovers_a_hotplug_and_does_not_take_a_second_lock() {
    let root = tempfile::tempdir().unwrap();
    let options = fake_roots(root.path());
    let session = silent_session();
    let controller = Controller::start(session.clone(), options.clone());
    assert_eq!(session.status().controller.state, ControllerState::Absent);

    let node = fake_sysfs(&options);
    // A FIFO is pollable, can be opened read/write, and supports the same advisory lock.
    assert!(Process::new("mkfifo").arg(node).status().unwrap().success());
    wait_for(&session, ControllerState::Connected);
    assert_eq!(controller.initial_status().state, ControllerState::Absent);

    let second = silent_session();
    let _other = Controller::start(second.clone(), options);
    let controller = second.status().controller;
    assert_eq!(controller.state, ControllerState::Busy);
    assert_eq!(controller.model.as_deref(), Some("M32"));
    assert_eq!(controller.verified, Some(true));
    assert!(controller.hint.is_none());
}

#[test]
fn reports_setup_hint_for_a_node_without_access() {
    let uid = Process::new("id").arg("-u").output().unwrap();
    assert!(uid.status.success());
    if uid.stdout == b"0\n" {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let options = fake_roots(root.path());
    let node = fake_sysfs(&options);
    fs::write(&node, []).unwrap();
    fs::set_permissions(&node, fs::Permissions::from_mode(0o000)).unwrap();

    let session = silent_session();
    let worker = Controller::start(session.clone(), options);
    let controller = session.status().controller;
    assert_eq!(worker.initial_status(), &controller);
    assert_eq!(controller.state, ControllerState::NoAccess);
    assert_eq!(controller.model.as_deref(), Some("M32"));
    assert_eq!(controller.verified, Some(true));
    assert_eq!(
        controller.hint.as_deref(),
        Some("Run fast-forward controller setup once.")
    );
}
