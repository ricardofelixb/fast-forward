//! Device-free regression tests for live CLAP playback.
#![forbid(unsafe_code)]

#[path = "support/plugin.rs"]
mod plugin;

use std::{
    fs,
    sync::{Arc, atomic::Ordering},
};

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::Render;
use ff_engine::{
    Session,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
};

use plugin::in_fixture;

// There is 48 frames of existing master lookahead, including when bypassed.
const LOOKAHEAD: usize = 48 * 2;

fn same_audio(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    assert_eq!(
        actual
            .iter()
            .zip(expected)
            .position(|(a, b)| a.to_bits() != b.to_bits()),
        None
    );
}

fn fixture() -> Document {
    let dir = tempfile::tempdir().expect("temporary project directory");
    let path = dir.path().join("song.ffp");
    fs::write(&path, include_str!("fixtures/plugin-track.ffp")).expect("write fixture");
    Document::new(Project::load(&path).expect("valid fixture"))
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid command"))
        .expect("apply edit");
}

#[test]
fn actual_callback_sizes_match_offline_without_source_delay() {
    if !in_fixture("actual_callback_sizes_match_offline_without_source_delay") {
        return;
    }
    let mut doc = fixture();
    edit(&mut doc, "track plugin", &["t2", "ff.fixture"]);
    edit(&mut doc, "track mute", &["t2", "off"]);
    edit(
        &mut doc,
        "note add",
        &["t1", "C4", "0.0010416666666666667", "0.004166666666666667"],
    );
    edit(&mut doc, "track add", &["native"]);
    edit(&mut doc, "note add", &["t3", "E4", "0", "0.02"]);
    let project = doc.project();
    let mut render = Render::new(project, Some(0.1))
        .prepare_instruments()
        .unwrap();
    let mut expected = [0.0; 4096];
    assert_eq!(render.try_read(&mut expected).unwrap(), 2048);
    drop(render);
    for size in [1, 31, 64, 257, 2048] {
        let before = ff_clap::fixture_instances();
        let (mut live, mut input) = LiveEngine::new(project, 48_000, Arc::default());
        assert_eq!(ff_clap::fixture_instances(), (before.0 + 2, before.1));
        let offsets = ff_clap::FIXTURE_OFFSETS.load(Ordering::Relaxed);
        input.transport(TransportCommand::Play);
        let mut actual = vec![0.0; 4096 + LOOKAHEAD];
        for chunk in actual.chunks_mut(size * 2) {
            let frames = ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed);
            live.process(chunk);
            // Two tracks consume exactly this callback, even for a short final span.
            assert_eq!(
                ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed) - frames,
                u32::try_from(chunk.len()).unwrap()
            );
        }
        same_audio(&actual[LOOKAHEAD..], &expected);
        assert_eq!(
            ff_clap::FIXTURE_OFFSETS.load(Ordering::Relaxed) > offsets,
            size != 1
        );
        drop(live);
        assert_eq!(ff_clap::fixture_instances().1, before.1 + 2);
    }
}

#[test]
fn loop_and_tempo_seek_boundaries_follow_the_project_clock() {
    if !in_fixture("loop_and_tempo_seek_boundaries_follow_the_project_clock") {
        return;
    }
    let mut doc = fixture();
    edit(&mut doc, "loop set", &["0", "0.016666666666666666"]);
    edit(&mut doc, "loop on", &[]);
    let (mut live, mut input) = LiveEngine::new(doc.project(), 48_000, Arc::default());
    let error = input.plugin_error("t2").unwrap();
    assert!(
        error
            .message()
            .contains("t2: CLAP instrument \"ff.fixture.missing\"")
    );
    let mut reference = Render::new(doc.project(), Some(0.1))
        .prepare_instruments()
        .unwrap();
    let mut cycle = [0.0; 512];
    assert_eq!(reference.try_read(&mut cycle).unwrap(), 256);
    input.transport(TransportCommand::Play);
    let mut actual = [0.0; 1024];
    for callback in actual.chunks_mut(514) {
        live.process(callback);
    }
    same_audio(&actual[LOOKAHEAD..512], &cycle[..512 - LOOKAHEAD]);
    same_audio(&actual[512..512 + LOOKAHEAD], &cycle[512 - LOOKAHEAD..]);
    same_audio(&actual[512 + LOOKAHEAD..], &cycle[..512 - LOOKAHEAD]);

    edit(&mut doc, "tempo set", &["125"]);
    input.update(doc.project());
    let seek = Ticks::try_from(4.0 / 960.0).unwrap();
    input.transport(TransportCommand::Seek(seek));
    // FF seeks to onsets at or after the new playhead, without chasing old gates.
    edit(&mut doc, "note remove", &["n1"]);
    let mut reference = Render::range(doc.project(), seek, None, Some(0.0), 48_000)
        .prepare_instruments()
        .unwrap();
    let mut expected = [0.0; 192];
    assert_eq!(reference.try_read(&mut expected).unwrap(), 96);
    let mut actual = [0.0; 192 + LOOKAHEAD];
    live.process(&mut actual);
    same_audio(&actual[LOOKAHEAD..], &expected);
}

#[test]
fn no_audio_session_does_not_activate_saved_instruments() {
    if !in_fixture("no_audio_session_does_not_activate_saved_instruments") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    fixture().project().save(&file).unwrap();
    let session = Session::start_with_options(
        Some(file),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let play = session.execute(Command::Play.into()).result.unwrap();
    assert!(play["warnings"][0].as_str().unwrap().contains("ff.fixture"));
    assert_eq!(ff_clap::fixture_instances(), (0, 0));
}

#[test]
fn history_refuses_to_restore_a_plugin_during_playback() {
    use ff_engine::input::{InputBackend, InputDevice, InputFailure, OpenedInput};
    struct NoInput;
    impl InputBackend for NoInput {
        fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
            Ok(Vec::new())
        }
        fn open(&mut self, _: &str) -> Result<OpenedInput, InputFailure> {
            Err(InputFailure::NotFound)
        }
    }
    if !in_fixture("history_refuses_to_restore_a_plugin_during_playback") {
        return;
    }
    let session = Session::start_with_input(None, false, NoInput).unwrap();
    let run = |name, args: &[&str]| {
        session
            .execute(Command::parse_text(name, args).unwrap().into())
            .result
    };
    run("track add", &["Keys"]).unwrap();
    run("track plugin", &["t1", "ff.fixture"]).unwrap();
    run("undo", &[]).unwrap();
    run("play", &[]).unwrap();
    let before = session.status();
    assert_eq!(run("redo", &[]).unwrap_err().code, "clap_live_swap");
    assert_eq!(session.status().revision, before.revision);
    assert_eq!(session.status().redo_depth, before.redo_depth);
    run("stop", &[]).unwrap();
    run("redo", &[]).unwrap();
    run("track patch", &["t1", "factory:init"]).unwrap();
    run("play", &[]).unwrap();
    assert_eq!(run("undo", &[]).unwrap_err().code, "clap_live_swap");
}
