//! Note commands against a saved project.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn saved(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["-p", "song.ffp"])
        .args(args)
        .output()
        .expect("ff starts")
}

fn ok(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = saved(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn project(dir: &Path) {
    let create = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["project", "new", "song.ffp"])
        .output()
        .expect("ff starts");
    assert!(create.status.success());
    ok(dir, &["track", "add", "lead"]);
}

#[test]
fn quantize_saves_note_starts_and_reports_edits_and_errors() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    ok(
        dir,
        &["note", "add", "t1", "C4", "0.37", "1", "--vel", "90"],
    );
    ok(dir, &["note", "add", "t1", "D4", "0.9", "1"]);

    assert_eq!(
        ok(dir, &["note", "quantize", "n1", "n2", "--grid", "0.25"]),
        b"Applied note quantize.\n"
    );
    let list: Value = serde_json::from_slice(&ok(dir, &["note", "list", "t1", "--json"])).unwrap();
    assert_eq!(
        list["notes"],
        json!([
            {"id": "n1", "pitch": 60, "start": 0.25, "length": 1.0, "vel": 90},
            {"id": "n2", "pitch": 62, "start": 1.0, "length": 1.0, "vel": 100}
        ])
    );
    let response: Value = serde_json::from_slice(&ok(
        dir,
        &["note", "quantize", "n1", "--grid", "0.25", "--json"],
    ))
    .unwrap();
    assert_eq!(response, json!({"command": "note quantize"}));

    let path = dir.join("song.ffp");
    let before = fs::read(&path).unwrap();
    let error = saved(
        dir,
        &["note", "quantize", "n1", "n9", "--grid", "1", "--json"],
    );
    assert_eq!(error.status.code(), Some(1));
    assert_eq!(error.stdout, b"");
    assert_eq!(
        serde_json::from_slice::<Value>(&error.stderr).unwrap(),
        json!({"error": {
            "code": "unknown_note",
            "message": "note \"n9\" does not exist.",
            "hint": "Use ff note list to find note IDs."
        }})
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    let help = String::from_utf8(ok(dir, &["note", "--help"])).unwrap();
    assert!(help.contains("quantize"));
    assert!(help.contains("ff note quantize n1 n2 --grid 0.25"));
}

#[test]
fn swing_reports_the_edit_and_saves_the_delayed_start() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    ok(dir, &["note", "add", "t1", "C4", "0.25", "1"]);
    assert_eq!(
        ok(
            dir,
            &["note", "swing", "n1", "--grid", "0.25", "--amount", "60"]
        ),
        b"Applied note swing.\n"
    );
    let list: Value = serde_json::from_slice(&ok(dir, &["note", "list", "t1", "--json"])).unwrap();
    assert_eq!(list["notes"][0]["start"], 0.3);
}
