//! Exercise the session, fake capture callbacks and the independent output clock.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
mod fake;

use std::{
    thread,
    time::{Duration, Instant},
};

use ff_engine::{SessionHandle, input::InputFailure};
use serde_json::Value;

use fake::{FakeInput, command, select};

fn status(session: &SessionHandle) -> Value {
    command(session, "hum status", &[])
}

fn wait(session: &SessionHandle, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let status = status(session);
        if ready(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "last status: {status}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn sing(fake: &FakeInput, channel: usize) {
    for block in 0..16 {
        let mut pcm = [0; 882];
        for (frame, pair) in pcm.chunks_exact_mut(2).enumerate() {
            let t = (block * 441 + frame) as f32 / 44_100.0;
            pair[channel] = (20_000.0 * (t * 440.0 * std::f32::consts::TAU).sin()) as i16;
        }
        fake.samples(0, |input| input.i16(&pcm));
        thread::sleep(Duration::from_millis(8));
    }
}

#[test]
fn hum_route_records_only_the_selected_channel_and_releases_on_control_loss() {
    let (fake, session) = FakeInput::session();
    assert_eq!(status(&session)["mode"], "off");
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    assert_eq!(status(&session)["mode"], "off");
    assert!(fake.is_empty());
    select(&session);
    let enabled = command(&session, "hum enable", &[]);
    assert_eq!(enabled["mode"], "active");
    assert_eq!(enabled["track"], "t1");
    assert_eq!(enabled["channel"], 2);
    assert_eq!(enabled["sample_rate_hz"], 44_100);
    assert_eq!(enabled["exclusive_midi"], true);
    assert_eq!(command(&session, "hum enable", &[]), enabled);
    command(&session, "record", &[]);
    sing(&fake, 0);
    assert!(status(&session)["held_pitch"].is_null());
    sing(&fake, 1);
    wait(&session, |s| s["held_pitch"] == 69);
    fake.report(0, InputFailure::Disconnected);
    let lost = wait(&session, |s| s["mode"] == "lost");
    assert_eq!(lost["reason"], "disconnected");
    assert!(lost["held_pitch"].is_null());
    assert_eq!(lost["exclusive_midi"], false);
    command(&session, "stop", &[]);
    let listed = command(&session, "note list", &["t1"]);
    let notes = listed["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0]["pitch"], 69);
    let off = command(&session, "hum disable", &[]);
    assert_eq!(off["mode"], "off");
    assert_eq!(command(&session, "hum disable", &[]), off);
}
