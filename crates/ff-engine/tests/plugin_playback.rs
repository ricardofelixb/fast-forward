//! Device-free regression tests for live CLAP playback.
#![forbid(unsafe_code)]

use std::{
    env, fs, process,
    sync::{Arc, atomic::Ordering},
};

use ff_core::{Command, Document, Project};
use ff_dsp::Render;
use ff_engine::{
    Session,
    live::{LiveEngine, TransportCommand},
};

fn in_fixture(test: &str) -> bool {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_some() {
        return true;
    }
    let plugins = tempfile::tempdir().expect("temporary plugin directory");
    fs::write(plugins.path().join("fixture.clap"), b"").expect("mock discovery entry");
    let output = process::Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", test])
        .env(ROOT, plugins.path())
        .output()
        .expect("run isolated fixture test");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    false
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
    // The live master already has 48 frames of lookahead, even in bypass.
    const LOOKAHEAD: usize = 48 * 2;
    for size in [1, 31, 64, 257, 2048] {
        let (mut live, mut input) = LiveEngine::new(project, 48_000, Arc::default());
        let before = ff_clap::fixture_instances();
        let offsets = ff_clap::FIXTURE_OFFSETS.load(Ordering::Relaxed);
        input.transport(TransportCommand::Play);
        let mut actual = [0.0; 4096 + LOOKAHEAD];
        for chunk in actual.chunks_mut(size * 2) {
            live.process(chunk);
        }
        assert_eq!(
            actual[LOOKAHEAD..]
                .iter()
                .zip(expected)
                .position(|(a, b)| a.to_bits() != b.to_bits()),
            None,
            "callback {size}"
        );
        assert_eq!(
            ff_clap::FIXTURE_OFFSETS.load(Ordering::Relaxed) > offsets,
            size != 1
        );
        drop(live);
        assert_eq!(ff_clap::fixture_instances().1, before.1 + 2);
    }
}

#[test]
fn history_refuses_to_restore_a_plugin_during_playback() {
    if !in_fixture("history_refuses_to_restore_a_plugin_during_playback") {
        return;
    }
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
