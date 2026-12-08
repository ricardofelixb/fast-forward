//! Mixer commands and track listing on a saved project.
#![forbid(unsafe_code)]

use std::process::Command;

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

#[path = "support/project.rs"]
mod fixture;

fn ok(command: &mut Command) -> String {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("ff writes UTF-8")
}

#[test]
fn master_edits_apply_to_a_saved_project() {
    let root = tempfile::tempdir().unwrap();
    let ff = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
        command
            .current_dir(root.path())
            .env("XDG_RUNTIME_DIR", "run");
        command
    };
    ok(ff().args(["project", "new", "song.ffp"]));
    let song = || {
        let mut command = ff();
        command.args(["-p", "song.ffp"]);
        command
    };
    assert_eq!(
        ok(song().args(["master", "volume", "-3"])),
        "Master at -3.0 dB.\n"
    );
    assert_eq!(
        ok(song().args(["master", "limiter", "off"])),
        "Limiter off.\n"
    );
    assert_eq!(ok(song().args(["master", "limiter"])), "Limiter on.\n");
    let invalid = song()
        .args(["master", "volume", "9", "--json"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&invalid.stderr).unwrap();
    assert_eq!(error["error"]["code"], "invalid_volume");
    let state: Value = serde_json::from_str(&ok(song().args(["state", "--json"]))).unwrap();
    assert_eq!(
        state["master"],
        json!({"volume_db": -3.0, "limiter": true, "limiter_gain_db": 0.0})
    );
}

#[test]
fn strip_edits_and_track_list() {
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
    ok(&mut song(&["track", "add", "lead"]));
    ok(&mut song(&["track", "add", "bass"]));
    assert_eq!(
        ok(&mut song(&["track", "pan", "t1", "-0.3"])),
        "Panned t1 to 30L.\n"
    );
    assert_eq!(
        ok(&mut song(&["track", "pan", "t2", "0.335"])),
        "Panned t2 to 34R.\n"
    );
    assert_eq!(
        ok(&mut song(&["track", "pan", "t2", "0"])),
        "Panned t2 to C.\n"
    );
    ok(&mut song(&["track", "mute", "t1"]));
    assert_eq!(ok(&mut song(&["track", "solo", "t1"])), "Soloed t1.\n");

    let rows: Value = serde_json::from_str(&ok(&mut song(&["track", "list", "--json"]))).unwrap();
    assert_eq!(rows["tracks"][0]["pan"], json!(-0.3));
    assert_eq!(rows["tracks"][0]["soloed"], json!(true));
    assert_eq!(rows["tracks"][0]["audible"], json!(true));
    assert_eq!(rows["tracks"][1]["audible"], json!(false));
    assert_cmd_snapshot!("track_list", song(&["track", "list"]));
    assert_eq!(ok(&mut song(&["track", "solo", "t1"])), "Unsoloed t1.\n");
    let reply: Value =
        serde_json::from_str(&ok(&mut song(&["track", "solo", "t1", "on", "--json"]))).unwrap();
    assert_eq!(reply, json!({"command": "track solo"}));

    assert_cmd_snapshot!("invalid_pan", song(&["track", "pan", "t1", "1.5"]));
}
