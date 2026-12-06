//! Session meter readings with and without an audio output.
#![forbid(unsafe_code)]

use std::sync::Arc;

use ff_core::{Command, Document, Project};
use ff_dsp::{MeterBank, SAMPLE_RATE};
use ff_engine::{
    Request,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
    session::Session,
};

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
    let reading = session.meters();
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
    for strip in reading.strips.iter().chain([&reading.master]) {
        assert_eq!(strip.left.to_bits(), 0);
        assert_eq!(strip.right.to_bits(), 0);
    }
    session
        .execute(Request::Command(Command::Quit { force: true }))
        .result
        .unwrap();
}
