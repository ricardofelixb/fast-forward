//! Exercise the session, fake capture callbacks and the independent output clock.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
mod fake;

use std::{
    thread,
    time::{Duration, Instant},
};

use ff_dsp::{HumNoteStream, HumSpan};
use ff_engine::{
    SessionHandle,
    input::{InputFailure, InputFormat},
};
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

fn sing(fake: &FakeInput, stream: usize, channel: usize, rate: usize) {
    let frames = rate / 100;
    let mut pcm = vec![0.0; 2 * frames];
    for block in 0..16 {
        for (frame, pair) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let t = (block * frames + frame) as f32 / rate as f32;
            pair[channel] = 0.6 * (t * 440.0 * std::f32::consts::TAU).sin();
        }
        fake.samples(stream, |input| input.f32(&pcm));
        thread::sleep(Duration::from_millis(8));
    }
}

#[test]
fn fake_capture_records_the_same_sung_edges_as_direct_dsp() {
    let rate = 44_100;
    let hop = rate as usize / 100;
    let pcm: Vec<_> = (0..55 * hop)
        .map(|frame| {
            let ms = frame as f32 * 1_000.0 / rate as f32;
            let (hz, gain) = if ms < 360.0 {
                let gain = if (160.0..200.0).contains(&ms) {
                    0.13 * (1.0 - 0.68 * (ms - 160.0) / 40.0)
                } else if (200.0..228.0).contains(&ms) {
                    0.36
                } else {
                    0.13
                };
                (185.0, gain)
            } else {
                (132.0, 0.18)
            };
            let phase = std::f32::consts::TAU * hz * ms / 1_000.0;
            gain * (phase.sin() + 0.4 * (2.0 * phase).sin())
        })
        .chain(std::iter::repeat_n(0.0, 20 * hop))
        .collect();
    let mut dsp = HumNoteStream::default();
    let mut edges = Vec::new();
    for (block, samples) in pcm.chunks(64).enumerate() {
        dsp.push(
            HumSpan {
                generation: 1,
                first_frame: (block * 64) as u64,
                rate,
                discontinuity: false,
                samples,
            },
            |edge| edges.push((edge.pitch, edge.velocity)),
        );
    }
    assert_eq!(
        edges,
        [(54, 100), (54, 0), (54, 100), (54, 0), (48, 100), (48, 0)]
    );

    let (fake, session) = FakeInput::session_with_format(InputFormat::F32);
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    select(&session);
    command(&session, "hum enable", &[]);
    command(&session, "record", &[]);
    // The null output and worker run independently. Pace capture below the
    // backlog limit; these wall-clock sleeps are not a latency measurement.
    let mut stereo = vec![0.0; 2 * hop];
    for block in pcm.chunks(hop) {
        for (pair, &sample) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(block) {
            pair[1] = sample;
        }
        fake.samples(0, |input| input.f32(&stereo));
        thread::sleep(Duration::from_millis(9));
    }
    let end = wait(&session, |s| s["held_pitch"].is_null());
    assert_eq!(end["dropped_frames"], 0);
    command(&session, "stop", &[]);
    let notes = command(&session, "note list", &["t1"]);
    let pitches: Vec<_> = notes["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note["pitch"].as_u64().unwrap())
        .collect();
    assert_eq!(pitches, [54, 54, 48], "{notes}");
}

#[test]
fn hum_route_records_only_the_selected_channel_and_releases_on_control_loss() {
    static DC: [f32; 4410] = [0.3; 4410];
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
    sing(&fake, 0, 0, 44_100);
    let quiet = status(&session);
    assert!(quiet["held_pitch"].is_null());
    let analysis = &quiet["analysis"];
    assert_eq!(analysis["state"], "too_quiet");
    assert_eq!(analysis["input_dbfs"], -120.0);
    assert!((-60.0..=-48.0).contains(&analysis["threshold_dbfs"].as_f64().unwrap()));

    fake.samples(0, |input| input.f32(&DC));
    wait(&session, |s| s["analysis"]["state"] == "unclear_pitch");
    sing(&fake, 0, 1, 44_100);
    let voiced = wait(&session, |s| s["held_pitch"] == 69);
    assert_eq!(voiced["analysis"]["state"], "detected");
    assert_eq!(voiced["analysis"]["pitch"], 69);
    fake.report(0, InputFailure::Disconnected);
    let lost = wait(&session, |s| s["mode"] == "lost");
    assert_eq!(lost["reason"], "disconnected");
    assert!(lost["held_pitch"].is_null());
    assert!(lost["analysis"].is_null());
    assert_eq!(lost["exclusive_midi"], false);
    command(&session, "stop", &[]);
    let listed = command(&session, "note list", &["t1"]);
    let notes = listed["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0]["pitch"], 69);
    command(&session, "undo", &[]);
    assert_eq!(
        command(&session, "note list", &["t1"])["notes"],
        serde_json::json!([])
    );
    let off = command(&session, "hum disable", &[]);
    assert_eq!(off["mode"], "off");
    assert_eq!(command(&session, "hum disable", &[]), off);
    assert_eq!(fake.open_count(), 1);
}

#[test]
fn hum_route_discards_backlog_without_rebinding_and_requires_opt_in_after_edits() {
    let (fake, session) = FakeInput::session();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let file = path.to_str().unwrap();
    command(&session, "track add", &["voice"]);
    command(&session, "track add", &["other"]);
    command(&session, "track input", &["t1", "2"]);
    command(&session, "track input", &["t2", "1"]);
    command(&session, "save", &[file]);
    command(&session, "open", &[file]);
    let saved = std::fs::read(&path).unwrap();
    let before = session.status();
    for _ in 0..3 {
        assert_eq!(status(&session)["mode"], "off");
    }
    assert!(fake.is_empty());

    select(&session);
    let queued = vec![12_000; 2 * 12000];
    let enabled = command(&session, "hum enable", &[]);
    sing(&fake, 0, 1, 44_100);
    let held = wait(&session, |s| s["held_pitch"] == 69);
    let already_dropped = held["dropped_frames"].as_u64().unwrap();
    fake.samples(0, |input| input.i16(&queued));
    let after = wait(&session, |s| {
        s["dropped_frames"].as_u64().unwrap() >= already_dropped + 12000
            && s["held_pitch"].is_null()
    });
    assert_eq!(after["generation"], enabled["generation"]);
    assert_eq!(after["mode"], "active");

    sing(&fake, 0, 1, 44_100);
    wait(&session, |s| s["held_pitch"] == 69);
    fake.report(0, InputFailure::Xrun); // No new block is needed to release.
    let old = enabled["generation"].as_u64().unwrap();
    wait(&session, |s| {
        s["generation"].as_u64().unwrap() > old && s["held_pitch"].is_null()
    });
    fake.samples(0, |input| input.i16(&queued));
    command(&session, "input select", &[fake::HIGH_RATE]);
    assert_eq!(fake.open_count(), 2);
    assert_eq!(status(&session)["reason"], "selection_changed");
    let high = command(&session, "hum enable", &[]);
    assert_eq!(high["sample_rate_hz"], 96_000);
    assert_eq!(high["channel"], 2);
    assert!(high["generation"].as_u64().unwrap() > old);
    fake.samples(0, |input| input.i16(&queued));
    assert!(status(&session)["held_pitch"].is_null());
    sing(&fake, 1, 1, 96_000);
    let held = wait(&session, |s| s["held_pitch"] == 69);
    let already_dropped = held["dropped_frames"].as_u64().unwrap();
    // At 96 kHz, the 8192-frame ring alone is less than 100 ms. Include the dropped tail.
    fake.samples(1, |input| input.i16(&queued));
    wait(&session, |s| {
        s["dropped_frames"].as_u64().unwrap() >= already_dropped + 12000
            && s["held_pitch"].is_null()
    });

    command(&session, "track arm", &["t2"]);
    assert_eq!(status(&session)["reason"], "arm_changed");
    let new_arm = command(&session, "hum enable", &[]);
    assert_eq!(new_arm["track"], "t2");
    assert_eq!(new_arm["channel"], 1);
    command(&session, "track input", &["t2", "2"]);
    assert_eq!(status(&session)["reason"], "channel_changed");
    assert_eq!(command(&session, "hum enable", &[])["channel"], 2);
    command(&session, "open", &[file, "--discard"]);
    assert_eq!(status(&session)["reason"], "project_replaced");
    assert_eq!(command(&session, "hum enable", &[])["track"], "t1");
    assert_eq!(command(&session, "hum disable", &[])["mode"], "off");
    assert_eq!(
        session.status().input.selected.as_deref(),
        Some(fake::HIGH_RATE)
    );
    assert_eq!(fake.open_count(), 2);
    assert_eq!(session.status().undo_depth, before.undo_depth);
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        1,
        "only the saved project"
    );
}
