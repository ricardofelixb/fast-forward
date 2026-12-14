//! Session meter readings with and without an audio output.
#![forbid(unsafe_code)]

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Document, Project};
use ff_dsp::{LiveSpectrum, MeterBank, MeterFrame, SAMPLE_RATE};
use ff_engine::{
    Request, Session, SessionHandle,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
};
use serde_json::Value;

#[path = "support/no_input.rs"]
mod no_input;

fn run(session: &SessionHandle, name: &str, args: &[&str]) -> Value {
    session
        .execute(Request::Command(
            Command::parse_text(name, args).expect("valid test command"),
        ))
        .result
        .expect("command succeeds")
}

fn wait_for<T>(timeout: Duration, mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for live telemetry"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn band_db(reading: &ff_dsp::SpectrumReading, hz: f64) -> f64 {
    reading
        .bands
        .iter()
        .find(|band| (band.hz - hz).abs() < 1e-6)
        .and_then(|band| band.level_db)
        .unwrap_or(-120.0)
}

#[test]
fn a_playing_callback_publishes_audible_and_silent_strips() {
    let mut doc = Document::new(Project::new("meters"));
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("track add", &["silent"]),
        ("note add", &["t1", "C4", "0", "2"]),
        ("return add", &["drive", "--effect", "drive"]),
        ("send set", &["t1", "r1", "-6"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let bank = Arc::new(MeterBank::default());
    let (mut engine, mut input) = LiveEngine::new(doc.project(), SAMPLE_RATE, Arc::clone(&bank));
    input.transport(TransportCommand::Play);
    engine.process(&mut [0.0; 2048]);
    let reading = bank.read();
    assert_eq!(
        reading
            .strips
            .iter()
            .map(|strip| strip.id.as_str())
            .collect::<Vec<_>>(),
        ["t1", "t2", "r1"]
    );
    assert!(reading.strips[0].left > 0.0);
    assert_eq!(reading.strips[1].left.to_bits(), 0);
    assert!(reading.strips[2].left > 0.0);
    assert!(reading.master.left > 0.0);
}

#[test]
fn explicitly_silent_sessions_list_current_strips_without_levels() {
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("note add", &["t1", "C4", "0", "2"]),
        ("return add", &["room"]),
        ("play", &[]),
    ] {
        session
            .execute(Request::Command(Command::parse_text(name, args).unwrap()))
            .result
            .unwrap();
    }
    let mut frame = MeterFrame::default();
    frame.set_levels([("t1", [1.0; 2]), ("r99", [1.0; 2])], [1.0; 2], -2.4);
    session.meters_into(&mut frame);
    let reading = session.meters();
    assert!(!frame.active());
    assert_eq!(frame.strips().count(), reading.strips.len());
    assert_eq!(frame.level("r99").map(f32::to_bits), [0; 2]);
    assert_eq!(frame.visible_reduction(), None);
    assert_eq!(
        reading
            .strips
            .iter()
            .map(|strip| strip.id.as_str())
            .collect::<Vec<_>>(),
        ["t1", "r1"]
    );
    assert_eq!(reading.master.id, "master");
    assert_eq!(reading.reduction_db.to_bits(), 0);
    assert_eq!(reading.master.chain_input.map(f32::to_bits), [0; 2]);
    assert_eq!(reading.master.stages, []);
    assert_eq!(session.watched_eq(), None);
    session.watch_eq(Some(("t1", "i1")));
    assert_eq!(session.watched_eq(), None);
    assert!(session.live_eq_spectrum().is_none());
    for strip in reading.strips.iter().chain([&reading.master]) {
        assert_eq!(frame.level(&strip.id).map(f32::to_bits), [0; 2]);
        assert_eq!(frame.chain_input(&strip.id).map(f32::to_bits), [0; 2]);
        assert_eq!(frame.stages_for(&strip.id).count(), 0);
        assert_eq!(strip.left.to_bits(), 0);
        assert_eq!(strip.right.to_bits(), 0);
        assert_eq!(strip.chain_input.map(f32::to_bits), [0; 2]);
        assert_eq!(strip.stages, []);
    }
    session
        .execute(Request::Command(Command::Quit { force: true }))
        .result
        .unwrap();
}

#[test]
fn live_session_meters_json_exposes_stage_peaks_and_compressor_reduction() {
    let session = Session::start_with_input(None, false, no_input::NoInput).unwrap();
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("note add", &["t1", "C4", "0", "4"]),
        ("loop set", &["0", "4"]),
        ("loop on", &[]),
        ("track insert add", &["t1", "eq"]),
        ("track insert add", &["t1", "compressor"]),
        (
            "track insert compressor",
            &[
                "t1",
                "i2",
                "--threshold-db",
                "-30",
                "--ratio",
                "8",
                "--attack-ms",
                "0.5",
                "--release-ms",
                "50",
            ],
        ),
        ("return add", &["bus"]),
        ("return effect add", &["r1", "compressor"]),
        ("return effect set", &["r1", "compressor1.threshold", "-30"]),
        ("return effect set", &["r1", "compressor1.ratio", "8"]),
        ("return effect set", &["r1", "compressor1.attack", "0.5"]),
        ("send set", &["t1", "r1", "0"]),
        ("master effect add", &["eq"]),
        ("master effect add", &["compressor"]),
        ("master effect set", &["compressor1.threshold", "-30"]),
        ("master effect set", &["compressor1.ratio", "8"]),
        ("master effect set", &["compressor1.attack", "0.5"]),
        ("play", &[]),
    ] {
        run(&session, name, args);
    }

    let json = wait_for(Duration::from_secs(3), || {
        let value = run(&session, "meters", &[]);
        let t1_comp = value["strips"][0]["inserts"][1]["reduction_db"].as_f64()?;
        let r1_comp = value["strips"][1]["inserts"][0]["reduction_db"].as_f64()?;
        let master_comp = value["master"]["inserts"][1]["reduction_db"].as_f64()?;
        (t1_comp < -0.5 && r1_comp < -0.5 && master_comp < -0.5).then_some(value)
    });

    // Existing fields stay intact while additive chain_input and inserts populate.
    let t1 = &json["strips"][0];
    assert_eq!(t1["id"], "t1");
    assert!(t1["peak_dbfs"].is_number());
    assert!(t1["left_dbfs"].is_number());
    assert!(t1["right_dbfs"].is_number());
    assert!(t1["chain_input"].is_number());
    assert_eq!(t1["inserts"][0]["insert"], "i1");
    assert!(t1["inserts"][0]["peak"].is_number());
    assert_eq!(t1["inserts"][0]["reduction_db"], Value::Null);
    assert_eq!(t1["inserts"][1]["insert"], "i2");
    assert!(t1["inserts"][1]["peak"].is_number());
    assert!(t1["inserts"][1]["reduction_db"].as_f64().unwrap() < -0.5);

    let r1 = &json["strips"][1];
    assert_eq!(r1["id"], "r1");
    assert!(r1["chain_input"].is_number());
    assert_eq!(r1["inserts"][0]["insert"], "compressor1");
    assert!(r1["inserts"][0]["peak"].is_number());
    assert!(r1["inserts"][0]["reduction_db"].as_f64().unwrap() < -0.5);

    let master = &json["master"];
    assert!(master["peak_dbfs"].is_number());
    assert!(master["reduction_db"].is_number());
    assert!(master["chain_input"].is_number());
    assert_eq!(master["inserts"][0]["insert"], "eq1");
    assert!(master["inserts"][0]["peak"].is_number());
    assert_eq!(master["inserts"][0]["reduction_db"], Value::Null);
    assert_eq!(master["inserts"][1]["insert"], "compressor1");
    assert!(master["inserts"][1]["peak"].is_number());
    assert!(master["inserts"][1]["reduction_db"].as_f64().unwrap() < -0.5);

    // Typed MeterFrame read API matches live telemetry.
    let mut frame = MeterFrame::default();
    session.meters_into(&mut frame);
    assert!(frame.chain_input("t1")[0] > 0.0);
    assert!(frame.stage_level("t1", "i1")[0] > 0.0);
    assert_eq!(frame.stage_reduction("t1", "i1"), None);
    assert!(frame.stage_reduction("t1", "i2").unwrap() < -0.5);
    assert!(frame.stage_reduction("r1", "compressor1").unwrap() < -0.5);
    assert!(frame.stage_reduction("master", "compressor1").unwrap() < -0.5);

    session.shutdown_and_wait();
}

#[test]
fn watched_eq_spectrum_tap_tracks_live_eq_edits_and_clears_via_session_handle() {
    let session = Session::start_with_input(None, false, no_input::NoInput).unwrap();
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("note add", &["t1", "C4", "0", "4"]),
        ("loop set", &["0", "4"]),
        ("loop on", &[]),
        ("track insert add", &["t1", "eq"]),
        ("play", &[]),
    ] {
        run(&session, name, args);
    }

    let mut analyzer = LiveSpectrum::new(SAMPLE_RATE);
    assert_eq!(session.watched_eq(), None);
    assert!(session.live_eq_spectrum_into(&mut analyzer).is_none());

    session.watch_eq(Some(("t1", "i1")));
    assert_eq!(session.watched_eq(), Some(("t1".into(), "i1".into())));

    let flat = wait_for(Duration::from_secs(3), || {
        session
            .live_eq_spectrum_into(&mut analyzer)
            .filter(|reading| !reading.silent && band_db(reading, 4_000.0) > -60.0)
    });
    assert_eq!(flat.bands.len(), 31);
    let flat_high = band_db(&flat, 4_000.0);

    // Apply a steep 400 Hz low-pass cut to the watched EQ and verify high energy drops live.
    run(
        &session,
        "track insert eq",
        &[
            "t1",
            "i1",
            "8",
            "--shape",
            "low_pass",
            "--frequency-hz",
            "400",
            "--slope",
            "24",
        ],
    );
    let filtered = wait_for(Duration::from_secs(3), || {
        session
            .live_eq_spectrum_into(&mut analyzer)
            .filter(|reading| !reading.silent && band_db(reading, 4_000.0) < flat_high - 12.0)
    });
    assert!(band_db(&filtered, 4_000.0) < flat_high - 12.0);

    // Clearing the watch immediately stops reporting live spectrum.
    session.watch_eq(None);
    assert_eq!(session.watched_eq(), None);
    assert!(session.live_eq_spectrum_into(&mut analyzer).is_none());
    assert!(session.live_eq_spectrum().is_none());

    session.shutdown_and_wait();
}
