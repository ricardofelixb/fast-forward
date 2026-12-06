//! The ordered insert chain is shared by MIDI and audio tracks on disk and live.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

use serde_json::{Value, json};

fn ff(dir: &Path, mode: &[&str], args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .args(mode)
        .args(args)
        .arg("--json");
    command
}

fn run(dir: &Path, mode: &[&str], args: &[&str]) -> Value {
    let output = ff(dir, mode, args).output().expect("ff starts");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("ff writes JSON")
}

#[test]
fn legacy_project_adds_and_reopens_ordered_inserts_on_both_track_kinds() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = dir.join("song.ffp");
    let disk = |args: &[&str]| run(dir, &["-p", "song.ffp"], args);
    run(dir, &[], &["project", "new", "song.ffp"]);
    let legacy = std::fs::read_to_string(&file).unwrap();
    assert!(!legacy.contains("\"inserts\""));
    assert!(!legacy.contains("\"insert\""));
    let list = |track| disk(&["track", "insert", "list", track]);
    assert_eq!(list("t1"), json!({"track": "t1", "inserts": []}));
    assert_eq!(list("t2")["inserts"], json!([]));

    let add = |track, kind| disk(&["track", "insert", "add", track, kind]);
    assert_eq!(add("t1", "eq"), json!({"track": "t1", "insert": "i1"}));
    assert_eq!(add("t1", "compressor")["insert"], "i2");
    assert_eq!(add("t2", "eq")["insert"], "i3");
    let first = list("t1");
    assert_eq!(first["inserts"][0]["kind"], "eq");
    assert_eq!(first["inserts"][1]["kind"], "compressor");
    disk(&["track", "insert", "move", "t1", "i2", "1"]);
    disk(&["track", "insert", "bypass", "t1", "i2", "on"]);
    let reopened = list("t1");
    assert_eq!(reopened["inserts"][0]["id"], "i2");
    assert_eq!(reopened["inserts"][0]["bypassed"], true);
    assert_eq!(reopened["inserts"][1], first["inserts"][0]);
    assert_eq!(list("t2")["inserts"][0]["id"], "i3");
    disk(&["track", "insert", "remove", "t1", "i1"]);
    assert_eq!(list("t1")["inserts"], json!([reopened["inserts"][0]]));
    assert_eq!(add("t1", "eq")["insert"], "i4");
}
