//! The ordered insert chain is shared by MIDI and audio tracks on disk and live.
#![forbid(unsafe_code)]

use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[path = "support/live.rs"]
mod support;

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
    ok(args, &ff(dir, mode, args).output().expect("ff starts"))
}

fn ok(args: &[&str], output: &Output) -> Value {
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

fn error(output: &Output) -> Value {
    assert!(!output.status.success());
    serde_json::from_slice::<Value>(&output.stderr).expect("ff writes an error")["error"].clone()
}

#[test]
fn live_batch_edits_settings_and_detector_removal_undo_restores_them() {
    let root = support::dirs();
    let root = root.path();
    let dir = root.join("server");
    let mut server = support::Live::start(root);
    let client = |args: &[&str]| support::run(root, &[args, &["--json"]].concat());
    let live = |args: &[&str]| ok(args, &client(args));
    let batch = |commands: &[Value]| {
        let mut child = support::ff(root, "client", &["batch", "--json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for command in commands {
            writeln!(input, "{command}").unwrap();
        }
        drop(input);
        child.wait_with_output().unwrap()
    };
    let list = |track| live(&["track", "insert", "list", track]);
    let eq = json!({"cmd": "track insert eq", "args": {"track": "t1", "insert": "i1", "band": 2,
        "frequency-hz": 950, "gain-db": -5, "q": 2}});
    let compressor = |detector| {
        json!({"cmd": "track insert compressor", "args": {
        "track": "t2", "insert": "i2", "threshold-db": -22, "ratio": 3,
        "attack-ms": 8, "release-ms": 160, "makeup-db": 2, "detector": detector}})
    };
    live(&["track", "add", "MIDI"]);
    live(&["track", "add", "Audio", "--audio"]);
    live(&["track", "insert", "add", "t1", "eq"]);
    live(&["track", "insert", "add", "t2", "compressor"]);
    let defaults = (list("t1"), list("t2"));
    assert_eq!(defaults.0["inserts"][0]["bands"][0]["kind"], "low_shelf");
    assert_eq!(defaults.1["inserts"][0]["detector"], "internal");
    for invalid in ["t2", "t9"] {
        let failure = error(&batch(&[eq.clone(), compressor(invalid)]));
        assert_eq!(failure["code"], "invalid_detector");
        assert!(failure["message"].as_str().unwrap().contains("line 2"));
        assert_eq!((list("t1"), list("t2")), defaults);
    }
    assert_eq!(
        ok(&["batch"], &batch(&[eq, compressor("t1")]))["applied"],
        2
    );
    let edited = (list("t1"), list("t2"));
    assert_eq!(
        edited.0["inserts"][0]["bands"][1],
        json!({
            "kind": "peak", "frequency_hz": 950.0, "gain_db": -5.0, "q": 2.0
        })
    );
    assert_eq!(
        edited.1["inserts"][0],
        json!({"id": "i2", "kind": "compressor", "bypassed": false,
        "threshold_db": -22.0, "ratio": 3.0, "attack_ms": 8.0, "release_ms": 160.0,
        "makeup_db": 2.0, "detector": "t1"})
    );
    live(&["undo"]);
    assert_eq!((list("t1"), list("t2")), defaults);
    live(&["redo"]);
    assert_eq!((list("t1"), list("t2")), edited);

    live(&["track", "remove", "t1"]);
    let mut cleared = edited.1.clone();
    cleared["inserts"][0]["detector"] = json!("internal");
    assert_eq!(list("t2"), cleared);
    live(&["undo"]);
    assert_eq!((list("t1"), list("t2")), edited);
    live(&["redo"]);
    assert_eq!(list("t2"), cleared);
    live(&["undo"]);
    live(&["save"]);
    live(&["quit"]);
    assert!(server.0.wait().unwrap().success());
    let disk = |track| {
        run(
            &dir,
            &["-p", "Untitled.ffp"],
            &["track", "insert", "list", track],
        )
    };
    assert_eq!((disk("t1"), disk("t2")), edited);
}

#[test]
fn invalid_saved_inserts_are_rejected_on_open() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mode = ["-p", "song.ffp"];
    run(dir, &[], &["project", "new", "song.ffp"]);
    run(dir, &mode, &["track", "insert", "add", "t1", "eq"]);
    run(dir, &mode, &["track", "insert", "add", "t2", "compressor"]);
    let path = dir.join("song.ffp");
    let original: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for (field, invalid, message) in [
        (
            "/tracks/1/inserts/0/id",
            json!("i1"),
            "duplicate or invalid ID",
        ),
        ("/tracks/1/inserts/0/id", json!("i02"), "invalid insert ID"),
        (
            "/tracks/1/inserts/0/detector",
            json!("t2"),
            "different existing track",
        ),
        (
            "/tracks/1/inserts/0/detector",
            json!("t9"),
            "different existing track",
        ),
        (
            "/tracks/1/inserts/0/attack_ms",
            json!(0),
            "compressor attack",
        ),
        ("/tracks/0/inserts/0/bands/0/gain_db", json!(25), "EQ gain"),
    ] {
        let mut invalid_file = original.clone();
        *invalid_file.pointer_mut(field).unwrap() = invalid;
        std::fs::write(&path, serde_json::to_vec(&invalid_file).unwrap()).unwrap();
        let output = ff(dir, &mode, &["track", "insert", "list", "t2"])
            .output()
            .unwrap();
        let failure = error(&output);
        assert!(
            failure["message"].as_str().unwrap().contains(message),
            "{failure}"
        );
    }
}

#[test]
fn undone_insert_ids_are_not_reused_in_a_live_session() {
    let root = support::dirs();
    let root = root.path();
    let mut server = support::Live::start(root);
    let client = |args: &[&str]| support::run(root, &[args, &["--json"]].concat());
    let live = |args: &[&str]| ok(args, &client(args));
    let add = ["track", "insert", "add", "t1", "eq"];
    live(&["track", "add", "MIDI"]);
    assert_eq!(live(&add)["insert"], "i1");
    live(&["undo"]);
    assert_eq!(
        live(&["track", "insert", "list", "t1"])["inserts"],
        json!([])
    );
    assert_eq!(live(&add)["insert"], "i2");
    live(&["save"]);
    live(&["quit"]);
    assert!(server.0.wait().unwrap().success());
    assert_eq!(
        run(&root.join("server"), &["-p", "Untitled.ffp"], &add)["insert"],
        "i3"
    );
}
