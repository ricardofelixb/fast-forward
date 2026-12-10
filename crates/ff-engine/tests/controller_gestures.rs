//! Gesture edits and Komplete Kontrol tap tempo without physical devices.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};

use ff_core::{Command, GestureId};
use ff_engine::{
    Controller, Request, Session, SessionHandle, audio::AudioOptions, controller::TapTempo,
};
use ff_kontrol::{Button, Controls, Level, encode, host_mode, models::Model, screen};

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

#[test]
fn gesture_requests_refuse_non_edits_without_side_effects() {
    let session = silent_session();
    let before = session.status();
    for request in [
        Command::Play.into(),
        Command::Status.into(),
        Request::Batch(vec![
            (1, Command::TempoSet { bpm: 90.0 }),
            (2, Command::Play),
        ]),
    ] {
        let reply = session.execute_gesture(request, GestureId(1));
        assert_eq!(reply.result.unwrap_err().code, "gesture_edit_only");
        assert_eq!(reply.revision, before.revision);
        assert_eq!(session.status(), before);
    }
}

#[test]
fn a_gesture_can_start_with_a_batch_and_keeps_publishing_edits() {
    let session = silent_session();
    let before = session.snapshot();
    let status = session.status();
    let gesture = GestureId(1);
    let batch = Request::Batch(vec![(1, Command::TempoSet { bpm: 90.0 })]);
    let first = session.execute_gesture(batch, gesture);
    first.result.unwrap();
    assert_eq!(first.revision, status.revision + 1);
    assert_eq!(session.snapshot().tempo().to_bits(), 90.0_f64.to_bits());
    let second = session.execute_gesture(Command::TempoSet { bpm: 110.0 }.into(), gesture);
    second.result.unwrap();
    assert_eq!(second.revision, status.revision + 2);
    assert_eq!(session.snapshot().tempo().to_bits(), 110.0_f64.to_bits());
    assert_eq!(session.status().undo_depth, status.undo_depth + 1);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(session.snapshot(), before);
}

#[test]
fn tap_tempo_averages_four_intervals_and_restarts_after_a_pause() {
    let mut tempo = TapTempo::default();
    let start = Instant::now();
    let mut tap = |ms| tempo.tap(start + Duration::from_millis(ms));
    assert_eq!(tap(0), None);
    assert_eq!(tap(500), Some(120.0));
    tap(750);
    tap(1_250);
    assert_eq!(tap(1_750), Some(137.1));
    assert_eq!(tap(2_500), Some(120.0));
    assert_eq!(tap(5_000), None);
    assert_eq!(tap(7_000), Some(30.0));
    assert_eq!(tap(9_100), None);
    assert_eq!(tap(9_150), Some(400.0));
}

#[test]
fn the_tempo_button_lights_shows_the_bpm_and_undoes_the_run_at_once() {
    let session = silent_session();
    let original = 77.0_f64;
    session
        .execute(Command::TempoSet { bpm: original }.into())
        .result
        .unwrap();
    let model = Model::M32;
    let (device, peer) = UnixDatagram::pair().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let _controller = Controller::start_with_device(session.clone(), model, device);
    let before = session.status();
    let receive = || {
        let mut data = [0; 1024];
        let length = peer.recv(&mut data).unwrap();
        data[..length].to_vec()
    };
    let led = |level| {
        controller::led_report(model, &[(Button::Tempo, level), (Button::Undo, Level::Dim)])
    };
    let bright = led(Level::Bright);
    let dim = led(Level::Dim);
    let mut page = screen::page("", 1, 1, &std::array::from_fn(|_| None));
    page.text(0, 7, "No knobs", 1);
    let idle = screen::reports(model, &page);
    assert_eq!(receive(), host_mode());
    assert_eq!(receive(), dim);
    for packet in &idle {
        assert_eq!(&receive(), packet);
    }
    let send_tempo = |pressed| {
        let mut controls = Controls::default();
        controls.set_button(Button::Tempo, pressed);
        peer.send(&encode(model, &controls)).unwrap();
    };
    let receive_led = |expected: &[u8]| {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let packet = receive();
            if packet.first() == expected.first() {
                assert_eq!(packet, expected);
                break;
            }
            assert!(Instant::now() < deadline, "missing the LED report");
        }
    };
    // The decoder uses the first valid report as its idle baseline.
    send_tempo(false);
    for tap in 0..4 {
        send_tempo(true);
        receive_led(&bright);
        assert_eq!(session.status().revision, before.revision + tap);
        if tap == 1 {
            let bpm = session.snapshot().tempo();
            assert_ne!(bpm.to_bits(), original.to_bits());
            let message = screen::message(&["Tempo", &format!("{bpm:.1} BPM")]);
            for packet in screen::reports(model, &message) {
                assert_eq!(receive(), packet);
            }
        }
        send_tempo(false);
        receive_led(&dim);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while receive() != idle[0] {
        assert!(Instant::now() < deadline, "Tempo message did not expire");
    }
    assert_eq!(receive(), idle[1]);
    assert_eq!(session.status().undo_depth, before.undo_depth + 1);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(session.snapshot().tempo().to_bits(), original.to_bits());
}
