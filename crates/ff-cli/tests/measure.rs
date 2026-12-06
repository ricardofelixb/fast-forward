//! Measure the same audio the CLI renders without writing to the project.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use hound::WavReader;
use insta_cmd::assert_cmd_snapshot;
use serde_json::Value;
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .args(args)
        .output()
        .expect("test binary can run")
}

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = ff(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn project(dir: &Path, args: &[&str]) -> Value {
    let output = run(dir, &[&["-p", "song.ffp", "--json"], args].concat());
    serde_json::from_slice(&output).expect("CLI prints JSON")
}

#[test]
fn cutoff_volume_and_mute_change_the_right_measurements() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    project(dir, &["track", "add", "lead"]);
    project(dir, &["patch", "new", "tone", "--from", "init"]);
    project(dir, &["track", "patch", "t1", "tone"]);
    project(dir, &["note", "add", "t1", "C3", "0", "4"]);
    let solo = || project(dir, &["measure", "--track", "t1"]);
    project(dir, &["block", "set", "tone", "filter1.cutoff", "8000"]);
    let bright = solo();
    project(dir, &["block", "set", "tone", "filter1.cutoff", "500"]);
    let dark = solo();
    assert!(dark["centroid_hz"].as_f64().unwrap() < bright["centroid_hz"].as_f64().unwrap());
    project(dir, &["track", "volume", "t1", "-6"]);
    let quiet = solo();
    let gain = quiet["peak_dbfs"].as_f64().unwrap() - dark["peak_dbfs"].as_f64().unwrap();
    assert!((gain + 6.0).abs() < 0.1, "measured volume change: {gain}");
    project(dir, &["track", "mute", "t1", "on"]);
    assert_eq!(project(dir, &["measure"])["silent"], true);
    assert_eq!(solo(), quiet);
    assert_eq!(quiet["scope"], "t1");
    assert_eq!(quiet["to"], 4.0);
}

#[test]
fn empty_project_is_silent_and_measure_is_a_query() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let list: Value = serde_json::from_slice(&run(dir, &["commands", "--json"])).unwrap();
    let spec = list["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "measure")
        .unwrap();
    assert_eq!(spec["kind"], "query");
    assert_eq!(spec["undoable"], false);
    let empty = project(dir, &["measure"]);
    assert_eq!(empty["silent"], true);
    assert_eq!(empty["scope"], "mix");
    assert_eq!(empty["clipped_samples"], 0);
    for key in ["peak_dbfs", "rms_dbfs", "lufs", "centroid_hz"] {
        assert_eq!(empty.get(key), Some(&Value::Null));
    }
    assert_eq!(run(dir, &["-p", "song.ffp", "measure"]), b"silent\n");
    let unknown = ff(
        dir,
        &["-p", "song.ffp", "measure", "--track", "t1", "--json"],
    );
    assert_eq!(unknown.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&unknown.stderr).unwrap();
    assert_eq!(error["error"]["code"], "unknown_track");
}

#[test]
fn measure_return_uses_audible_sends_and_rejects_a_second_scope() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for args in [
        &["track", "add", "lead"][..],
        &["note", "add", "t1", "C4", "0", "2"],
        &["return", "add", "room", "--effect", "reverb"],
        &["send", "set", "t1", "r1", "-6"],
    ] {
        project(dir, args);
    }
    let wet = || project(dir, &["measure", "--return", "r1"]);
    let audible = wet();
    assert_eq!(audible["scope"], "r1");
    assert_eq!(audible["silent"], false);
    assert!(audible["lufs"].is_number());
    let text = run(dir, &["-p", "song.ffp", "measure", "--return", "r1"]);
    assert!(
        String::from_utf8(text)
            .unwrap()
            .lines()
            .any(|line| line.starts_with("scope") && line.ends_with("r1"))
    );
    project(dir, &["track", "mute", "t1", "on"]);
    assert_eq!(wet()["silent"], true);
    for (args, code) in [
        (&["--return", "r1", "--track", "t1"][..], "cli_error"),
        (&["--return", "r2"], "unknown_return"),
    ] {
        let out = ff(
            dir,
            &[&["-p", "song.ffp", "measure", "--json"][..], args].concat(),
        );
        assert_eq!(out.status.code(), Some(1));
        let reply: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(reply["error"]["code"], code);
        if code == "cli_error" {
            let message = reply["error"]["message"].as_str().unwrap();
            assert!(message.contains("--track") && message.contains("--return"));
        }
    }
}

#[test]
fn loud_mix_is_limited_in_the_measurement_and_wav() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    project(dir, &["patch", "new", "direct"]);
    project(dir, &["cable", "add", "direct", "note.vel", "out.in"]);
    project(dir, &["track", "add", "lead", "--patch", "direct"]);
    project(dir, &["track", "volume", "t1", "6"]);
    for pitch in ["C4", "E4", "G4"] {
        project(dir, &["note", "add", "t1", pitch, "0", "1", "--vel", "127"]);
    }
    let limited = project(dir, &["measure"]);
    assert!(limited["peak_dbfs"].as_f64().unwrap() <= -1.0);
    assert_eq!(limited["clipped_samples"], 0);
    assert!(limited["limiter_reduction_db"].as_f64().unwrap() < 0.0);
    let track = project(dir, &["measure", "--track", "t1"]);
    assert_eq!(track["limiter_reduction_db"], 0.0);
    assert!(track["peak_dbfs"].as_f64().unwrap() > 0.0);
    assert_cmd_snapshot!(
        "limited_measure",
        Command::new(env!("CARGO_BIN_EXE_ff"))
            .current_dir(dir)
            .args(["-p", "song.ffp", "measure"])
    );
    project(dir, &["render", "limited.wav", "--bits", "32f"]);
    let mut wav = WavReader::open(dir.join("limited.wav")).unwrap();
    let ceiling = 10.0_f64.powf(-1.0 / 20.0);
    assert!(
        wav.samples::<f32>()
            .all(|sample| f64::from(sample.unwrap().abs()) <= ceiling)
    );
    project(dir, &["master", "limiter", "off"]);
    let raw = project(dir, &["measure"]);
    assert_eq!(raw["limiter_reduction_db"], 0.0);
    assert_eq!(raw["peak_dbfs"], track["peak_dbfs"]);
}

#[test]
fn ranged_mix_matches_the_wav_including_tail() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    project(dir, &["track", "add", "lead"]);
    project(dir, &["note", "add", "t1", "C3", "0", "4"]);
    let range = ["--from", "1", "--to", "2", "--tail", "0.25"];
    project(dir, &[&["render", "range.wav"], &range[..]].concat());
    let file = dir.join("song.ffp");
    let before = fs::read(&file).unwrap();
    let result = project(dir, &[&["measure"], &range[..]].concat());
    assert_eq!(before, fs::read(&file).unwrap());
    assert_eq!(result["from"], 1.0);
    assert_eq!(result["to"], 2.0);
    assert_eq!(result["duration_s"], 0.75);
    let mut wav = WavReader::open(dir.join("range.wav")).unwrap();
    let samples: Vec<f32> = wav.samples().collect::<Result<_, _>>().unwrap();
    let expected = serde_json::to_value(ff_dsp::measure(&samples, wav.spec().sample_rate)).unwrap();
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&result[key], value, "{key}");
    }
    let text = String::from_utf8(run(dir, &["-p", "song.ffp", "measure"])).unwrap();
    for unit in [" s", " dBFS", " LUFS", " Hz", "no"] {
        assert!(text.lines().any(|line| line.ends_with(unit)), "{text}");
    }
    let gap = project(dir, &["measure", "--from", "8", "--to", "9"]);
    assert_eq!(gap["silent"], true);
}
