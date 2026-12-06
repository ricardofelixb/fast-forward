//! Switch and move volume automation in a saved project.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

use serde_json::{Value, json};

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["-p", "song.ffp"])
        .args(args)
        .output()
        .expect("ff starts");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn run_json(dir: &Path, args: &[&str]) -> Value {
    let output = run(dir, &[args, &["--json"]].concat());
    serde_json::from_slice(&output).expect("ff writes JSON")
}

#[test]
fn a_saved_off_lane_still_lists_its_value_but_measures_the_base() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    run(dir, &["project", "new", "song.ffp"]);
    run(dir, &["track", "add", "lead"]);
    run(dir, &["note", "add", "t1", "C4", "0", "4"]);
    run(dir, &["track", "volume", "t1", "-6"]);
    let measure = || run_json(dir, &["measure", "--track", "t1"]);
    let base = measure();
    run(dir, &["automation", "set", "t1", "volume", "0", "-20"]);
    run(dir, &["automation", "set", "t1", "volume", "32", "-40"]);
    assert_ne!(measure(), base);
    let off = run(dir, &["automation", "enable", "t1", "volume", "off"]);

    let args = ["automation", "list", "t1", "--at", "16"];
    let list = run_json(dir, &args);
    let lane = &list["tracks"][0]["lanes"][0];
    assert_eq!(lane["enabled"], false);
    assert_eq!(lane["status"], "off");
    assert_eq!(lane["value"], -30.0);
    assert_eq!(lane["base"], -6.0);
    assert!(run(dir, &args).starts_with(b"t1  lead  volume off = -30.0 dB\n"));
    assert_eq!(measure(), base);
    assert_eq!(off, b"Updated t1 volume automation.\n");

    let moved = run_json(
        dir,
        &[
            "automation",
            "move",
            "t1",
            "volume",
            "32",
            "--to",
            "24",
            "--value",
            "-48",
        ],
    );
    assert_eq!(moved["lane"]["enabled"], false);
    assert_eq!(
        moved["lane"]["points"][1],
        json!({"beat": 24.0, "value": -48.0})
    );
    assert_eq!(measure(), base);
}

#[test]
fn command_listing_includes_undoable_edits_for_both_operations() {
    let dir = tempfile::tempdir().unwrap();
    let list = run_json(dir.path(), &["commands"]);
    let entries = list["commands"].as_array().unwrap();
    for name in ["automation enable", "automation move"] {
        let entry = entries.iter().find(|entry| entry["name"] == name).unwrap();
        assert_eq!(entry["kind"], "edit");
        assert_eq!(entry["undoable"], true);
        assert_eq!(entry["needs_app"], false);
    }
}
