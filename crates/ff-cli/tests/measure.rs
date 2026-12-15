//! Measure the same audio the CLI renders without writing to the project.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use hound::WavReader;
use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::tempdir;

#[path = "support/live/server.rs"]
mod server;

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .args(args);
    command
}

fn ff(dir: &Path, args: &[&str]) -> Output {
    command(dir, args).output().expect("test binary can run")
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
fn measure_reports_side_to_mid_for_mix_track_return_and_file() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    project(dir, &["note", "add", "t1", "C4", "0", "4"]);
    let key = "side_to_mid_db";
    assert_eq!(project(dir, &["measure"]).get(key), Some(&Value::Null));
    project(dir, &["track", "pan", "t1", "-1"]);
    for args in [&["measure"][..], &["measure", "--track", "t1"]] {
        assert!(project(dir, args)[key].as_f64().unwrap().abs() < 0.001);
    }
    project(dir, &["render", "panned.wav"]);
    let args = ["audio", "measure", "panned.wav"];
    let file: Value =
        serde_json::from_slice(&run(dir, &[&args[..], &["--json"]].concat())).unwrap();
    assert!(file[key].as_f64().unwrap().abs() < 0.001);
    let text = String::from_utf8(run(dir, &args)).unwrap();
    assert!(
        text.lines()
            .any(|line| line.starts_with("side/mid") && line.ends_with("0.0 dB"))
    );

    project(dir, &["track", "pan", "t1", "0"]);
    project(dir, &["return", "add", "wide"]);
    project(dir, &["return", "effect", "add", "r1", "chorus"]);
    project(dir, &["send", "set", "t1", "r1", "-6"]);
    assert!(project(dir, &["measure", "--return", "r1"])[key].is_number());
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
    for key in [
        "peak_dbfs",
        "rms_dbfs",
        "lufs",
        "centroid_hz",
        "true_peak_dbtp",
        "plr_db",
        "phase_correlation",
        "low_phase_correlation",
        "low_mono_loss_db",
        "small_speaker",
    ] {
        assert_eq!(empty.get(key), Some(&Value::Null));
    }
    assert_eq!(run(dir, &["-p", "song.ffp", "measure"]), b"silent\n");
    let unknown = ff(
        dir,
        &["-p", "song.ffp", "measure", "--track", "t9", "--json"],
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
        &["note", "add", "t1", "C4", "0", "2"][..],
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
fn measure_return_includes_the_saved_clap_echoes_and_their_tail() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("song.ffp");
    let installed = dir.join("installed");
    fs::create_dir(&installed).unwrap();
    fs::write(installed.join("fixture-live.clap"), []).unwrap();
    fs::write(
        &path,
        include_str!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    project(dir, &["return", "add", "Echo"]);
    project(dir, &["send", "set", "t1", "r1", "0"]);

    let mut song: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    song["next_id"]["insert"] = json!(2);
    song["returns"][0]["effects"] = json!([{
        "id":"i1", "kind":"clap", "clap_id":"ff.effect",
        "state":"AAAAAAAA4D8AAAAAAADwPw==" // Feedback 0.5, mix 1.0.
    }]);
    fs::write(&path, song.to_string()).unwrap();
    let measure = |extra: &[&str]| -> Value {
        let output = command(
            dir,
            &["-p", "song.ffp", "--json", "measure", "--return", "r1"],
        )
        .env("HOME", dir)
        .env("CLAP_PATH", &installed)
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
        .args(extra)
        .output()
        .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let wet = measure(&[]);
    assert_eq!(wet["scope"], "r1");
    assert_eq!(wet["silent"], false);
    let duration = wet["duration_s"].as_f64().unwrap();
    assert!(
        (12.8..30.0).contains(&duration),
        "expected 128 echo periods, got {duration} s"
    );
    assert_eq!(measure(&["--tail", "0.04"])["silent"], true);

    project(dir, &["return", "effect", "bypass", "r1", "i1", "on"]);
    let dry = measure(&[]);
    assert_eq!(dry["silent"], false);
    assert_eq!(
        wet["peak_dbfs"], dry["peak_dbfs"],
        "first echo has the send level"
    );
    assert!(dry["duration_s"].as_f64().unwrap() < 0.2);
}

#[test]
fn measure_pad_matches_a_track_with_only_that_pads_notes() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for line in [
        "kit new beats",
        "kit pad set beats 36 factory:kick --pitch 31 --label Kick",
        "kit pad set beats 39 factory:clap --label Clap",
        "track patch t1 beats",
        "clip add t1 0 4",
        "note add t1 36 0 0.5 --vel 78",
        "note add t1 39 1 0.5 --vel 98",
        "clip loop c1 2",
        "track volume t1 -8",
        "track pan t1 0.3",
        "track mute t1 on",
    ] {
        project(dir, &line.split_whitespace().collect::<Vec<_>>());
    }
    let file = dir.join("song.ffp");
    let before = fs::read(&file).unwrap();
    for (selector, scope, other, range) in [
        (
            "36",
            "t1 pad 36 (Kick)",
            "n2",
            &["--from", "4.01", "--tail", "0.25"][..],
        ),
        (
            "Eb2",
            "t1 pad 39 (Clap)",
            "n1",
            &["--from", "4", "--to", "6", "--tail", "0.25"],
        ),
    ] {
        let measure = [&["measure", "--track", "t1"], range].concat();
        let args = [&measure[..], &["--pad", selector]].concat();
        let mut isolated = project(dir, &args);
        assert_eq!(isolated["scope"], scope);
        assert_eq!(isolated["silent"], false);
        assert_eq!(before, fs::read(&file).unwrap());

        fs::write(dir.join("one-pad.ffp"), &before).unwrap();
        run(dir, &["-p", "one-pad.ffp", "note", "remove", other]);
        let output = run(
            dir,
            &[&["-p", "one-pad.ffp", "--json"], &measure[..]].concat(),
        );
        let expected: Value = serde_json::from_slice(&output).unwrap();
        isolated["scope"] = Value::from("t1");
        assert_eq!(isolated, expected);
    }

    let args = ["measure", "--track", "t1", "--pad", "clap"];
    let text = run(dir, &[&["-p", "song.ffp"], &args[..]].concat());
    let text = String::from_utf8(text).unwrap();
    assert!(
        text.lines()
            .any(|line| line.starts_with("scope") && line.ends_with("t1 pad 39 (Clap)"))
    );
    let expected = project(dir, &args);
    fs::create_dir(dir.join("run")).unwrap();
    let _live = server::Live::spawn(
        command(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"]),
        &dir.join("run"),
    );
    let actual: Value =
        serde_json::from_slice(&run(dir, &[&args[..], &["--json"]].concat())).unwrap();
    assert_eq!(actual["scope"], "t1 pad 39 (Clap)");
    assert_eq!(actual, expected);
}

#[test]
fn measure_pad_reports_invalid_scope_and_empty_ranges() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let error = |args: &[&str], code: &str, message: &str| {
        let out = ff(
            dir,
            &[&["-p", "song.ffp", "measure", "--json"], args].concat(),
        );
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let reply: Value = serde_json::from_slice(&out.stderr).expect("JSON error");
        assert_eq!(reply["error"]["code"], code);
        let actual = reply["error"]["message"].as_str().expect("error message");
        assert!(actual.contains(message), "{actual}");
    };
    error(&["--pad", "36"], "cli_error", "--pad requires --track");
    error(
        &["--track", "t1", "--pad", "36"],
        "invalid_patch",
        "not a kit",
    );
    for line in [
        "track patch t1 factory:drums",
        "note add t1 36 0 0.5",
        "note add t1 39 1 0.5",
        "note add t1 36 2 0.5",
    ] {
        project(dir, &line.split_whitespace().collect::<Vec<_>>());
    }
    error(
        &["--track", "t1", "--pad", "40"],
        "missing_pad",
        "no pad at MIDI note 40",
    );
    for args in [
        &["--track", "t1", "--pad", "Snare"][..],
        &["--track", "t1", "--pad", "36", "--from", "0.5", "--to", "2"],
        &["--track", "t1", "--pad", "36", "--from", "4"],
    ] {
        error(args, "no_pad_notes", "in the requested range");
    }
}

#[test]
fn loud_mix_is_limited_in_the_measurement_and_wav() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    project(dir, &["patch", "new", "direct"]);
    project(dir, &["cable", "add", "direct", "note.vel", "out.in"]);
    project(dir, &["track", "patch", "t1", "direct"]);
    project(dir, &["track", "volume", "t1", "6"]);
    for pitch in ["C4", "E4", "G4"] {
        project(dir, &["note", "add", "t1", pitch, "0", "1", "--vel", "127"]);
    }
    let limited = project(dir, &["measure"]);
    assert!(limited["peak_dbfs"].as_f64().unwrap() <= -1.0);
    assert!(limited["true_peak_dbtp"].as_f64().unwrap() <= -1.0);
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
    let export: Value =
        serde_json::from_slice(&run(dir, &["audio", "measure", "limited.wav", "--json"])).unwrap();
    assert!(export["true_peak_dbtp"].as_f64().unwrap() <= -1.0);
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
    project(dir, &["note", "add", "t1", "C3", "0", "4"]);
    let range = ["--from", "1", "--to", "2", "--tail", "0.25"];
    project(
        dir,
        &[&["render", "range.wav", "--bits", "32f"], &range[..]].concat(),
    );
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
    let file: Value =
        serde_json::from_slice(&run(dir, &["audio", "measure", "range.wav", "--json"])).unwrap();
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(result.get(key), Some(value), "project: {key}");
        assert_eq!(file.get(key), Some(value), "audio file: {key}");
    }
    for args in [
        &["-p", "song.ffp", "measure"][..],
        &["audio", "measure", "range.wav"],
    ] {
        let text = String::from_utf8(run(dir, args)).unwrap();
        for unit in [" s", " dBFS", " LUFS", " Hz", "no"] {
            assert!(text.lines().any(|line| line.ends_with(unit)), "{text}");
        }
        for (label, unit) in [
            ("true peak", " dBTP"),
            ("PLR", " dB"),
            ("phase correlation", "1.00"),
            ("low phase correlation", "1.00"),
            ("low mono loss", "0.0 dB"),
            ("small speaker", " dB rel. RMS"),
            ("speaker upper bass", " dB rel. speaker"),
        ] {
            assert!(
                text.lines()
                    .any(|line| line.starts_with(label) && line.ends_with(unit)),
                "{text}"
            );
        }
    }
    let gap = project(dir, &["measure", "--from", "8", "--to", "9"]);
    assert_eq!(gap["silent"], true);
}
