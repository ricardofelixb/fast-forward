//! Edit and inspect volume breakpoints in saved projects.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.current_dir(dir).args(["-p", "song.ffp"]).args(args);
    command
}

fn run_json(dir: &Path, args: &[&str]) -> Value {
    let output = ff(dir, args).arg("--json").output().expect("ff starts");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("ff writes JSON")
}

#[path = "support/project.rs"]
mod fixture;

fn project(dir: &Path) {
    fixture::save_empty(&dir.join("song.ffp"));
    run_json(dir, &["track", "add", "lead"]);
    run_json(dir, &["track", "volume", "t1", "-12"]);
    run_json(dir, &["track", "add", "drums", "--audio"]);
}

#[test]
fn disk_queries_show_the_lane_base_points_and_interpolated_value() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    project(dir);
    run_json(dir, &["automation", "set", "t1", "volume", "32", "-60"]);
    let result = run_json(dir, &["automation", "set", "t1", "volume", "0", "0"]);
    let points = json!([{"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": -60.0}]);
    let lane = json!({"target": "volume", "enabled": true, "points": points});
    assert_eq!(result, json!({"track": "t1", "lane": lane}));
    let mut expected = json!({"tracks": [{"id": "t1", "name": "lead", "lanes": [{
        "target": "volume", "enabled": true, "status": "active", "unit": "dB",
        "min": -60.0, "max": 6.0, "scale": "linear", "base": -12.0, "stepped": false, "points": points
    }]}]});
    assert_eq!(run_json(dir, &["automation", "list", "t1"]), expected);
    expected["tracks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "t2", "name": "drums", "lanes": []}));
    expected["tracks"][0]["lanes"][0]["value"] = json!(-30.0);
    assert_eq!(
        run_json(dir, &["automation", "list", "--at", "16"]),
        expected
    );
    assert_cmd_snapshot!("list_at", ff(dir, &["automation", "list", "--at", "16"]));
    let state = run_json(dir, &["state"]);
    assert_eq!(state["tracks"][0]["automation"], json!([lane]));
    assert_eq!(state["tracks"][1]["automation"], json!([]));
}

#[test]
fn wire_batch_saves_the_same_file_as_individual_edits() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let path = dir.join("song.ffp");
    project(dir);
    let before = fs::read(&path).unwrap();
    run_json(dir, &["automation", "set", "t1", "volume", "32", "-60"]);
    run_json(dir, &["automation", "set", "t1", "volume", "0", "0"]);
    let expected = fs::read(&path).unwrap();
    fs::write(&path, before).unwrap();

    let mut child = ff(dir, &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(br#"{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":32,"value":-60}}
{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":0,"value":0}}
"#).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(path).unwrap(), expected);
}
