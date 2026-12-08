//! Saved-project mixer queries and return command output.
#![forbid(unsafe_code)]

use std::process::Command;

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

fn ok(command: &mut Command) -> String {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("ff writes UTF-8")
}

#[path = "support/project.rs"]
mod fixture;

#[test]
fn mixer_lists_ordered_strips_with_sends_and_effects() {
    let root = tempfile::tempdir().unwrap();
    let ff = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
        command
            .current_dir(root.path())
            .env("XDG_RUNTIME_DIR", "run");
        command
    };
    let song = |args: &[&str]| {
        let mut command = ff();
        command.args(["-p", "song.ffp"]).args(args);
        command
    };
    fixture::save_empty(&root.path().join("song.ffp"));
    for args in [
        &["track", "add", "lead"][..],
        &["track", "add", "keys"],
        &["track", "volume", "t1", "-6"],
        &["track", "pan", "t1", "-0.3"],
        &["track", "mute", "t1"],
        &["track", "solo", "t1"],
        &["master", "volume", "-3"],
        &["master", "limiter", "off"],
    ] {
        ok(&mut song(args));
    }
    assert_eq!(
        ok(&mut song(&["return", "add", "verb", "--effect", "reverb"])),
        "Added return r1.\n"
    );
    assert_cmd_snapshot!(
        "invalid_effect",
        song(&["return", "effect", "add", "r1", "osc"])
    );
    ok(&mut song(&["return", "effect", "add", "r1", "delay"]));
    assert_eq!(
        ok(&mut song(&["send", "set", "t1", "r1", "-12"])),
        "Sent t1 to r1 at -12.0 dB.\n"
    );
    ok(&mut song(&["send", "set", "t2", "r1", "-9"]));
    let mixer = || serde_json::from_str::<Value>(&ok(&mut song(&["mixer", "--json"]))).unwrap();
    assert_eq!(
        mixer(),
        json!({
            "master": {"volume_db": -3.0, "limiter": false, "limiter_gain_db": 0.0},
            "tracks": [
                {"id": "t1", "name": "lead", "volume_db": -6.0, "pan": -0.3, "muted": true, "soloed": true,
                 "audible": true, "sends": [{"return": "r1", "level_db": -12.0}]},
                {"id": "t2", "name": "keys", "volume_db": 0.0, "pan": 0.0, "muted": false, "soloed": false,
                 "audible": false, "sends": [{"return": "r1", "level_db": -9.0}]}
            ],
            "returns": [{"id": "r1", "name": "verb", "volume_db": 0.0, "pan": 0.0, "muted": false,
                         "effects": [{"id": "reverb1", "kind": "reverb", "params": {"mix": 1.0}},
                                     {"id": "delay1", "kind": "delay", "params": {}}]}]
        })
    );
    assert_cmd_snapshot!("mixer", song(&["mixer"]));
    ok(&mut song(&["return", "remove", "r1"]));
    let stripped = mixer();
    assert_eq!(stripped["returns"], json!([]));
    assert!(
        stripped["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["sends"] == json!([]))
    );
}
