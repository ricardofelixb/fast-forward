//! Mixer commands and track listing on a saved project.
#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::process::Command;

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
fn strip_edits_and_track_list() {
    let root = tempfile::tempdir().unwrap();
    let ff = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
        command
            .current_dir(root.path())
            .env("XDG_RUNTIME_DIR", root.path());
        command
    };
    let song = |args: &[&str]| {
        let mut command = ff();
        command.args(["-p", "song.ffp"]).args(args);
        command
    };
    ok(ff().args(["project", "new", "song.ffp"]));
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
    insta::assert_snapshot!("track_list", ok(&mut song(&["track", "list"])));
    assert_eq!(ok(&mut song(&["track", "solo", "t1"])), "Unsoloed t1.\n");
    let reply: Value =
        serde_json::from_str(&ok(&mut song(&["track", "solo", "t1", "on", "--json"]))).unwrap();
    assert_eq!(reply, json!({"command": "track solo"}));

    // Snapshot only the result, not the temp directory or the binary's path.
    let output = song(&["track", "pan", "t1", "1.5"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    insta::assert_snapshot!("invalid_pan", String::from_utf8(output.stderr).unwrap());
}
