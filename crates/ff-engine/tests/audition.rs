//! Patch auditions through a silent session and the device-independent callback.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use std::{
    str::FromStr,
    sync::{Arc, mpsc},
};

use ff_core::{Command, CommandError, Document, Pitch, Project, Ticks};
use ff_dsp::{AudioPool, SAMPLE_RATE, live_changes};
use ff_engine::{
    Request, Session,
    audio::AudioOptions,
    live::{EngineInput, LiveEngine, TransportCommand},
};
use serde_json::json;

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("valid test command")
}

fn preview(
    input: &mut EngineInput,
    patch: &str,
    length: f64,
    track: Option<&str>,
) -> Result<(), CommandError> {
    let (pitch, length) = note(length);
    input.audition(patch, pitch, 100, length, track)
}

fn note(length: f64) -> (Pitch, Ticks) {
    (
        Pitch::from_str("C4").expect("valid pitch"),
        Ticks::try_from(length).expect("valid length"),
    )
}

fn samples(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    engine.process(&mut out);
    out
}

fn peak(out: &[f32]) -> f32 {
    out.iter().map(|sample| sample.abs()).fold(0.0, f32::max)
}

#[test]
fn a_session_audition_neither_edits_nor_publishes() {
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for cmd in [
        command("track add", &["lead"]),
        command("track add", &["bass"]),
        Command::Undo,
    ] {
        session.execute(cmd.into()).result.unwrap();
    }
    let before = session.status();
    let snapshot = session.snapshot();
    let (send, updates) = mpsc::channel();
    session.subscribe(move |status| {
        let _sent = send.send(status.revision);
    });
    let audition = command("patch audition", &["lead"]);
    assert_eq!(
        session.execute(audition.into()).result.unwrap(),
        json!({"command":"patch audition","patch":"lead"})
    );
    assert_eq!(session.status(), before);
    assert!(Arc::ptr_eq(&snapshot, &session.snapshot()));
    assert!(updates.try_recv().is_err());

    let error = session
        .execute(Request::Batch(vec![
            (1, command("track mute", &["t1"])),
            (2, command("patch audition", &["lead"])),
        ]))
        .result
        .unwrap_err();
    assert!(
        error
            .message
            .contains("patch audition is not an individual project edit."),
        "{error}"
    );
    assert!(!session.snapshot().tracks()[0].muted());
    assert_eq!(session.status(), before);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(session.snapshot().tracks(), []);
}

#[test]
fn shadowed_auditions_use_the_requested_graph() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("growth.ffp");
    std::fs::write(
        &file,
        include_bytes!("../../ff-core/tests/fixtures/pre-growth.ffp"),
    )
    .unwrap();
    let project = Project::load(&file).unwrap();
    let hear = |project: &Project, reference| {
        let (mut engine, mut input) = engine::new(project, SAMPLE_RATE);
        preview(&mut input, reference, 1.0, None).unwrap();
        samples(&mut engine, 4800)
    };
    let local = hear(&project, "warm-pad");
    let factory = hear(&project, "factory:warm-pad");
    assert_eq!(local, hear(&project, "sub-bass"));
    assert_eq!(factory, hear(&Project::new("empty"), "warm-pad"));
    assert_ne!(local, factory);
}

#[test]
fn qualifying_a_factory_reference_does_not_replace_its_live_graph() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(command("track add", &[])).unwrap();
    let bare = doc.project().clone();
    doc.execute(command("track patch", &["t1", "factory:init"]))
        .unwrap();
    let qualified_revision = doc.revision();
    assert_eq!(doc.project().tracks()[0].patch(), "factory:init");
    let pool = AudioPool::default();
    assert!(live_changes(&bare, doc.project(), SAMPLE_RATE, (&pool, &pool)).is_empty());
    doc.execute(command("track patch", &["t1", "init"]))
        .unwrap();
    assert_eq!(doc.revision(), qualified_revision);
    assert_eq!(doc.project().tracks()[0].patch(), "factory:init");
}

#[test]
fn an_audition_sounds_stopped_without_moving_the_transport() {
    let (mut engine, mut input) = engine::new(&Project::new("empty"), SAMPLE_RATE);
    let before = input.status();
    assert!(!before.playing);
    preview(&mut input, "lead", 1.0, None).unwrap();
    assert!(peak(&samples(&mut engine, 480)) > 0.01);
    samples(&mut engine, 96_000);
    assert!(peak(&samples(&mut engine, 480)) < f32::EPSILON);
    assert_eq!(input.status(), before);
}

#[test]
fn an_audition_uses_track_gain_even_if_muted() {
    let mut document = Document::new(Project::new("song"));
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("track mute", &["t1", "on"]),
        ("track volume", &["t1", "-12"]),
    ] {
        document.execute(command(name, args)).unwrap();
    }
    let play = |track| {
        let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
        preview(&mut input, "lead", 1.0, track).unwrap();
        peak(&samples(&mut engine, 4_800))
    };
    let full = play(None);
    let muted = play(Some("t1"));
    assert!(muted > 0.01);
    assert!((muted / full - 10.0_f32.powf(-12.0 / 20.0)).abs() < 1e-6);
}

#[test]
fn stop_shortens_an_audition_during_playback() {
    let project = Project::new("empty");
    let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(&project, SAMPLE_RATE);
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Play);
        preview(input, "lead", 10.0, None).unwrap();
    }
    assert!(peak(&samples(&mut engine, 4_800)) > 0.01);
    assert!(input.status().playing);
    assert!(input.status().position > 0.0);
    samples(&mut control, 4_800);
    input.transport(TransportCommand::Stop);
    samples(&mut engine, 48_000);
    samples(&mut control, 48_000);
    assert!(peak(&samples(&mut engine, 480)) < f32::EPSILON);
    assert!(peak(&samples(&mut control, 480)) > 0.01);
}

#[test]
fn invalid_auditions_do_not_sound() {
    let project = Project::new("empty");
    let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
    let unknown_patch = preview(&mut input, "nope", 1.0, None).unwrap_err();
    assert_eq!(
        unknown_patch.message(),
        project.patch("nope").unwrap_err().message()
    );
    let unknown_track = preview(&mut input, "lead", 1.0, Some("nope")).unwrap_err();
    assert_eq!(
        unknown_track.message(),
        project.track("nope").unwrap_err().message()
    );
    for (flag, message) in [
        ("--vel", "velocity must be from 1 to 127."),
        ("--length", "length must be positive."),
    ] {
        let error = Command::parse_text("patch audition", &["lead", flag, "0"]).unwrap_err();
        assert_eq!(error.message(), message);
    }
    assert!(peak(&samples(&mut engine, 480)) < f32::EPSILON);
}

#[test]
fn a_burst_keeps_only_the_latest_waiting_audition_and_does_not_hold_up_mute() {
    let mut document = Document::new(Project::new("song"));
    document.execute(command("track add", &["lead"])).unwrap();
    document
        .execute(command("note add", &["t1", "C2", "0", "4"]))
        .unwrap();
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    for _ in 0..29 {
        preview(&mut input, "warm-pad", 1.0, None).unwrap();
    }
    preview(&mut input, "lead", 1.0, None).unwrap();
    document
        .execute(command("track mute", &["t1", "on"]))
        .unwrap();
    input.update(document.project());

    samples(&mut engine, 480);
    input.reclaim();
    samples(&mut engine, 480);
    input.reclaim();
    let (mut reference, mut reference_input) = engine::new(document.project(), SAMPLE_RATE);
    preview(&mut reference_input, "lead", 1.0, None).unwrap();
    samples(&mut reference, 480);
    let lookahead_frames = 48;
    let actual = samples(&mut engine, 480 + lookahead_frames);
    let expected = samples(&mut reference, 480 + lookahead_frames);
    // The live delay still holds part of the mute fade from the previous block.
    assert_eq!(
        actual[lookahead_frames * 2..],
        expected[lookahead_frames * 2..]
    );
}
