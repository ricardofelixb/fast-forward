//! Patch auditions through a silent session and the device-independent callback.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use std::sync::{Arc, mpsc};

use ff_core::{CatalogKind, Command, CommandError, Document, Project, Ticks};
use ff_dsp::{AudioPool, Mixer, SAMPLE_RATE, live_changes, render};
use ff_engine::{
    Request, Session,
    audio::AudioOptions,
    live::{EngineInput, LiveEngine, TransportCommand},
    media,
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
    input
        .audition(patch, None, None, Some(ticks(length)), track)
        .map(|_| ())
}

fn ticks(beats: f64) -> Ticks {
    Ticks::try_from(beats).expect("valid test length")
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
        json!({"command":"patch audition","patch":"lead","pitch":60,"vel":100,"length":1.0})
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
fn kit_audition_leaves_session_state_and_offline_audio_unchanged() {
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
        command("kit new", &["beats"]),
        command("kit pad set", &["beats", "36", "factory:init"]),
        command("track add", &["drums", "--patch", "beats"]),
        command("note add", &["t1", "36", "0", "1"]),
        command("track arm", &["t1"]),
        Command::Record,
    ] {
        session.execute(cmd.into()).result.unwrap();
    }
    let before = session.status();
    let snapshot = session.snapshot();
    let offline = render(&snapshot, None);
    for args in [&["beats"][..], &["beats", "--pad", "36"][..]] {
        session
            .execute(command("kit audition", args).into())
            .result
            .unwrap();
    }
    let mut after = session.status();
    // The silent session still advances playback on its own callback clock.
    assert!(after.transport.position >= before.transport.position);
    after.transport.position = before.transport.position;
    assert_eq!(after, before);
    assert!(Arc::ptr_eq(&snapshot, &session.snapshot()));
    assert_eq!(render(&session.snapshot(), None), offline);
    let error = session
        .execute(Request::Batch(vec![(
            1,
            command("kit audition", &["beats"]),
        )]))
        .result
        .unwrap_err();
    assert!(
        error
            .message
            .contains("kit audition is not an individual project edit.")
    );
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
fn kit_catalog_sparse_preview_matches_scheduled_notes_independent_of_tempo() {
    for (keys, roles) in [
        (&[36, 38, 42][..], [36, 38, 42]),
        (&[7, 65, 127][..], [7, 65, 127]),
        (&[7, 127][..], [7, 127, 7]),
        (&[38, 65][..], [38, 38, 65]),
    ] {
        let mut document = Document::new(Project::new("kit"));
        document.execute(command("kit new", &["beats"])).unwrap();
        for &key in keys.iter().rev() {
            let play = (key % 48 + 36).to_string();
            document
                .execute(command(
                    "kit pad set",
                    &["beats", &key.to_string(), "factory:init", "--pitch", &play],
                ))
                .unwrap();
        }
        document.execute(command("tempo set", &["93"])).unwrap();
        let project = document.project().clone();
        let duration = 2 * SAMPLE_RATE as usize;
        for pad in [None, Some(keys[0])] {
            let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
            let before = input.status();
            input
                .audition_kit("beats", pad.map(|key| key.to_string().parse().unwrap()))
                .unwrap();
            let actual = samples(&mut engine, duration);
            assert_eq!(input.status(), before);

            let mut scheduled = Document::new(project.clone());
            for cmd in [
                command("tempo set", &["150"]),
                command("track add", &["reference", "--patch", "beats"]),
            ] {
                scheduled.execute(cmd).unwrap();
            }
            let add = |doc: &mut Document, key: u8, step: u8, velocity: &str| {
                doc.execute(command(
                    "note add",
                    &[
                        "t1",
                        &key.to_string(),
                        &(f64::from(step) * 0.625).to_string(),
                        "0.3",
                        "--vel",
                        velocity,
                    ],
                ))
                .unwrap();
            };
            if let Some(key) = pad {
                add(&mut scheduled, key, 0, "100");
            } else {
                for step in 0..8 {
                    let drum = match step % 4 {
                        0 => Some(roles[0]),
                        2 => Some(roles[1]),
                        _ => None,
                    };
                    if let Some(key) = drum {
                        add(&mut scheduled, key, step, "100");
                    }
                    if drum != Some(roles[2]) {
                        add(&mut scheduled, roles[2], step, "80");
                    }
                }
            }
            let mut expected = vec![0.0; duration * 2];
            Mixer::new(scheduled.project()).process(&mut expected);
            assert!(peak(&expected) > 0.01);
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| (a - b).abs() < 1e-6),
                "keys: {keys:?}, pad: {pad:?}"
            );
        }
    }
}

#[test]
fn kit_audition_requires_media_only_for_the_pads_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kit.ffp");
    let mut doc = Document::new(Project::new("kit"));
    for cmd in [
        command("patch new", &["sampled"]),
        command("block add", &["sampled", "sampler"]),
        command("cable add", &["sampled", "sampler1.out", "out.in"]),
        command("kit new", &["beats"]),
        command("kit pad set", &["beats", "36", "sampled"]),
        command("kit pad set", &["beats", "38", "factory:init"]),
    ] {
        doc.execute(cmd).unwrap();
    }
    let mut sample = command(
        "sample set",
        &[
            "sampled",
            "sampler1",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/tone-stereo.flac"
            ),
        ],
    );
    media::prepare_for_project(&mut sample, Some(dir.path()), doc.project()).unwrap();
    doc.execute(sample).unwrap();

    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input
        .audition_kit("beats", Some("36".parse().unwrap()))
        .unwrap();
    assert!(peak(&samples(&mut engine, 1_000)) > 0.01);

    std::fs::remove_file(dir.path().join("audio/tone-stereo.flac")).unwrap();
    let error = input.audition_kit("beats", None).unwrap_err();
    assert_eq!(error.code(), "missing_audio");
    assert!(error.message().contains("audio/tone-stereo.flac"));
    input
        .audition_kit("beats", Some("38".parse().unwrap()))
        .unwrap();
    assert!(peak(&samples(&mut engine, 1_000)[1_200..]) > 0.01);
}

#[test]
fn kit_catalog_factory_previews_play_repeatably_from_mapped_pads_while_stopped() {
    let project = Project::new("factory");
    for entry in project
        .catalog()
        .filter(|entry| entry.kind() == CatalogKind::Kit)
    {
        let reference = entry.id.reference();
        let (kit, _) = project.resolve_kit(&reference).unwrap();
        let preview = ff_core::KitPreview::new(kit, None).unwrap();
        assert_eq!(preview.duration_ms(), 2_000);
        for hit in preview.hits() {
            assert!(
                kit.pads().iter().any(|pad| pad.note == hit.note),
                "{reference}"
            );
        }
        let play = || {
            let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
            let before = input.status();
            assert!(!before.playing);
            input.audition_kit(&reference, None).unwrap();
            let audio = samples(&mut engine, 2 * SAMPLE_RATE as usize);
            assert_eq!(input.status(), before);
            audio
        };
        let audio = play();
        assert!(peak(&audio) > 0.01, "{reference}");
        assert_eq!(audio, play(), "{reference}");
    }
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
