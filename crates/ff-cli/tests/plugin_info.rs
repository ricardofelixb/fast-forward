//! Read latency through the offline CLI and from already active plugins.
#![forbid(unsafe_code)]

use std::{fs, process::Output};

use ff_core::Command;
use ff_engine::Session;
use no_input::NoInput;
use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn expected_effect(id: &str) -> Value {
    json!({
        "target": id, "plugin": "ff.effect.latency", "name": "Fixture Delayed Effect",
        "vendor": "", "kinds": ["effect"], "latency_frames": 32, "buffer_frames": 64,
        "latency_ms": 2.0
    })
}

#[test]
fn disk_reports_plugin_and_buffer_latency() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let system = dir.join("system");
    fs::create_dir(&system).unwrap();
    fs::write(system.join("fixture-live.clap"), []).unwrap();
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir)
            .env("CLAP_PATH", "")
            .env("FF_TEST_CLAP_SYSTEM_ROOT", &system)
            .args(["-p", "song.ffp"])
            .args(args)
            .output()
            .unwrap()
    };
    ok(run(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect.latency",
    ]));
    let info = |id: &str| -> Value {
        serde_json::from_slice(&ok(run(&["plugin", "info", id, "--json"]))).unwrap()
    };
    assert_eq!(info("i1"), expected_effect("i1"));
    assert_eq!(
        ok(run(&["plugin", "info", "i1"])),
        b"i1  Fixture Delayed Effect  latency 96 frames (2.0 ms)\n"
    );
    let instrument = info("t1");
    assert_eq!(instrument["kinds"], json!(["instrument"]));
    assert_eq!(instrument["buffer_frames"], 0);
    assert_eq!(instrument["latency_frames"], 0);
    let missing = run(&["plugin", "info", "t2", "--json"]);
    assert_eq!(missing.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(error["error"]["code"], "clap_unavailable");
}

#[test]
fn session_reads_live_plugins_and_can_query_without_audio() {
    if !plugin::in_fixture("session_reads_live_plugins_and_can_query_without_audio") {
        return;
    }
    for audio in [true, false] {
        let session = Session::start_with_input(None, !audio, NoInput).unwrap();
        let run = |name, args: &[&str]| {
            let args: Vec<_> = args.iter().map(ToString::to_string).collect();
            session
                .execute(
                    Command::parse_text(name, &args)
                        .expect("valid fixture command")
                        .into(),
                )
                .result
                .expect("fixture command succeeds")
        };
        run("track add", &["lead"]);
        run("track plugin", &["t1", "ff.fixture"]);
        run("return add", &["echo"]);
        run(
            "return effect add",
            &["r1", "clap", "--plugin", "ff.effect.latency"],
        );
        assert_eq!(run("plugin info", &["i1"]), expected_effect("i1"));
        let before = ff_clap::fixture_instances();
        assert_eq!(run("plugin info", &["t1"])["buffer_frames"], 0);
        assert_eq!(
            ff_clap::fixture_instances().0 - before.0,
            usize::from(!audio)
        );
    }
}
