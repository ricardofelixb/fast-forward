//! Clip commands against a saved project.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::TempDir;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.current_dir(dir).args(args);
    command
}

fn run(command: &mut Command) -> Vec<u8> {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[path = "support/project.rs"]
mod fixture;

fn project(args: &[&str]) -> TempDir {
    let dir = tempfile::tempdir().expect("test directory");
    fixture::save_empty(&dir.path().join("song.ffp"));
    for name in args {
        run(&mut saved(dir.path(), &["track", "add", name]));
    }
    dir
}

fn saved(dir: &Path, args: &[&str]) -> Command {
    let mut command = ff(dir, &["-p", "song.ffp"]);
    command.args(args);
    command
}

fn json_run(command: &mut Command) -> Value {
    serde_json::from_slice(&run(command.arg("--json"))).expect("ff writes JSON")
}

#[test]
fn lists_clips_by_track_then_start_and_shows_only_the_requested_track() {
    let dir = project(&["lead", "bass"]);
    let dir = dir.path();
    assert_eq!(
        run(&mut saved(dir, &["clip", "add", "t1", "8.5", "4"])),
        b"Added clip c1.\n"
    );
    assert_eq!(
        json_run(&mut saved(dir, &["clip", "add", "t2", "0", "2"])),
        json!({"clip": "c2"})
    );
    run(&mut saved(dir, &["note", "add", "t1", "C4", "9", "1"]));

    let before = json_run(&mut saved(dir, &["measure"]));
    run(&mut saved(dir, &["clip", "loop", "c1", "4"]));
    let after = json_run(&mut saved(dir, &["measure"]));
    assert!(after["duration_s"].as_f64().unwrap() > before["duration_s"].as_f64().unwrap());
    let state = json_run(&mut saved(dir, &["state"]));
    assert_eq!(state["tracks"][0]["clips"][0]["span_ticks"], 15360);
    run(&mut saved(dir, &["clip", "span", "c1", "10"]));

    let lead = json!({"muted": false, "id": "c1", "track": "t1", "start": 8.5, "length": 4.0, "span": 10.0, "loops": 3, "end": 18.5, "notes": 1});
    let bass = json!({"muted": false, "id": "c2", "track": "t2", "start": 0.0, "length": 2.0, "span": 2.0, "loops": 1, "end": 2.0, "notes": 0});
    assert_eq!(
        json_run(&mut saved(dir, &["clip", "list"])),
        json!({"clips": [lead, bass]})
    );
    assert_eq!(
        json_run(&mut saved(dir, &["clip", "list", "t2"])),
        json!({"clips": [bass]})
    );
    assert_cmd_snapshot!("clip_list", saved(dir, &["clip", "list"]));

    run(&mut saved(dir, &["clip", "add", "t1", "0", "4"]));
    let clips = json_run(&mut saved(dir, &["clip", "list", "t1"]));
    assert_eq!(clips["clips"][0]["id"], "c3");
    assert_eq!(clips["clips"][1]["id"], "c1");
}

#[test]
fn lists_audio_track_kinds_and_clip_files() {
    let dir = project(&["lead"]);
    let dir = dir.path();
    run(&mut saved(dir, &["clip", "add", "t1", "0", "4"]));
    run(&mut saved(dir, &["track", "add", "drums", "--audio"]));
    let tracks = json_run(&mut saved(dir, &["track", "list"]));
    assert_eq!(tracks["tracks"][0]["kind"], "notes");
    assert_eq!(tracks["tracks"][1]["kind"], "audio");
    assert_cmd_snapshot!("audio_track_list", saved(dir, &["track", "list"]));

    let path = dir.join("song.ffp");
    let mut project: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    project["tracks"][1]["clips"] = json!([{
        "id":"c2", "start":0, "length":4, "loops":2, "notes":[],
        "audio":{"file":"audio/kick.wav", "seconds":1.5, "offset":0.25, "gain_db":-3.0},
    }]);
    project["next_id"]["clip"] = json!(3);
    fs::write(&path, project.to_string()).unwrap();
    assert_cmd_snapshot!("audio_clip_list", saved(dir, &["clip", "list"]));
    assert_cmd_snapshot!(
        "audio_clip_list_json",
        saved(dir, &["clip", "list", "--json"])
    );
    assert_cmd_snapshot!("audio_state_json", saved(dir, &["state", "--json"]));

    run(&mut saved(dir, &["audio", "fade", "c2", "--in", "0.5"]));
    let mut expected = json_run(&mut saved(dir, &["clip", "list", "t2"]));
    run(&mut saved(
        dir,
        &["audio", "pitch", "c2", "-2", "--cents", "15"],
    ));
    expected["clips"][0]["pitch_cents"] = json!(-185);
    assert_eq!(json_run(&mut saved(dir, &["clip", "list", "t2"])), expected);
    assert_eq!(
        json_run(&mut saved(dir, &["state"]))["tracks"][1]["clips"][0]["audio"]["pitch_cents"],
        -185
    );
    let text = String::from_utf8(run(&mut saved(dir, &["clip", "list", "t2"]))).unwrap();
    assert!(
        text.contains("kick.wav -2 st +15 c  fade in 0.5b"),
        "{text}"
    );
}

#[test]
fn disabling_a_clip_updates_queries_and_silences_track_measurement() {
    let dir = project(&["lead"]);
    let dir = dir.path();
    run(&mut saved(dir, &["note", "add", "t1", "C4", "0", "2"]));
    let measure = || json_run(&mut saved(dir, &["measure", "--track", "t1"]));
    assert!(measure()["peak_dbfs"].is_number());
    // State is the saved project format, which omits a clip's default `muted: false`.
    assert!(json_run(&mut saved(dir, &["state"]))["tracks"][0]["clips"][0]["muted"].is_null());
    run(&mut saved(dir, &["clip", "mute", "c1"]));
    assert_eq!(
        json_run(&mut saved(dir, &["clip", "list"]))["clips"][0]["muted"],
        true
    );
    assert_eq!(
        json_run(&mut saved(dir, &["state"]))["tracks"][0]["clips"][0]["muted"],
        true
    );
    assert!(
        String::from_utf8(run(&mut saved(dir, &["clip", "list"])))
            .unwrap()
            .contains("muted")
    );
    assert_eq!(measure()["peak_dbfs"], Value::Null);
    run(&mut saved(dir, &["clip", "mute", "c1", "off"]));
    assert!(measure()["peak_dbfs"].is_number());
}

#[test]
fn reports_overlap_and_removes_clips_with_their_notes() {
    let dir = project(&["lead"]);
    let dir = dir.path();
    run(&mut saved(dir, &["clip", "add", "t1", "8", "4"]));
    run(&mut saved(dir, &["note", "add", "t1", "C4", "9", "1"]));
    let overlap = ["clip", "add", "t1", "10", "4"];
    let error = saved(dir, &overlap).arg("--json").output().unwrap();
    assert_eq!(error.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&error.stderr).unwrap(),
        json!({
            "error": {
                "code": "clip_overlap",
                "message": "clip c2 would overlap c1 (beats 8 to 12) on t1.",
                "hint": "Move or remove c1, or choose another start."
            }
        })
    );
    assert_cmd_snapshot!("clip_overlap", saved(dir, &overlap));

    run(&mut saved(dir, &["clip", "add", "t1", "12", "4"]));
    run(&mut saved(dir, &["clip", "remove", "c1", "c2"]));
    assert_eq!(
        json_run(&mut saved(dir, &["clip", "list"])),
        json!({"clips": []})
    );
    assert_eq!(
        json_run(&mut saved(dir, &["note", "list", "t1"])),
        json!({"notes": []})
    );
}
