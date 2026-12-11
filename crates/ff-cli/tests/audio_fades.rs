//! Clip fades through the CLI and live undo history.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Output};

use hound::{SampleFormat, WavSpec, WavWriter};
use serde_json::Value;

#[path = "support/live.rs"]
mod live;

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn constant_wave(path: &Path) {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut wave = WavWriter::create(path, spec).expect("create WAV");
    for _ in 0..96_000 {
        wave.write_sample(8192_i16).expect("write sample");
    }
    wave.finalize().expect("close WAV");
}

#[test]
fn fades_survive_saving_and_crossfades_follow_butt_joints() {
    let temp = live::dirs();
    let root = temp.path();
    let path = root.join("server/song.ffp");
    live::project::save_empty(&path);
    constant_wave(&root.join("server/tone.wav"));
    for edit in [
        "audio import tone.wav --length 2",
        "clip copy c1 2",
        "audio offset c2 0.5",
        "track add notes",
        "clip add t2 0 4",
    ] {
        let mut cmd = live::ff(root, "server", &["-p", "song.ffp"]);
        cmd.args(edit.split_whitespace());
        success(cmd.output().unwrap());
    }
    let original = fs::read(&path).unwrap();
    let _live = live::Live::start(root);
    let run = |args: &[&str]| success(live::run(root, args));
    run(&["open", "../server/song.ffp"]);
    run(&["save"]);
    assert_eq!(fs::read(&path).unwrap(), original);

    let json = |args: &[&str]| -> Value {
        serde_json::from_slice(&run(&[args, &["--json"]].concat())).unwrap()
    };
    let error = |args: &[&str]| -> Value {
        let output = live::run(root, &[args, &["--json"]].concat());
        assert_eq!(output.status.code(), Some(1));
        serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"].clone()
    };
    let list = || json(&["clip", "list"])["clips"].clone();
    let measure = || json(&["measure", "--track", "t1", "--from", "1.75", "--to", "2.25"]);
    let hard = measure()["rms_dbfs"].as_f64().unwrap();
    let invalid = error(&["audio", "fade", "c1", "--in", "1", "--out", "2"]);
    assert_eq!(invalid["code"], "invalid_fade");
    assert!(invalid["message"].as_str().unwrap().contains("2 beats"));
    assert_eq!(error(&["audio", "fade", "c1"])["code"], "invalid_argument");
    assert_eq!(
        error(&["audio", "fade", "c3", "--in", "1"]),
        error(&["audio", "gain", "c3", "0"])
    );

    run(&[
        "audio", "fade", "c1", "--in", "1", "--out", "1", "--curve", "linear",
    ]);
    let faded = list();
    assert_eq!(faded[0]["fade_in"], 1.0);
    assert_eq!(faded[0]["fade_out"], 1.0);
    assert_eq!(faded[0]["curve"], "linear");
    run(&["save"]);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let audio = &saved["tracks"][0]["clips"][0]["audio"];
    for field in ["fade_in", "fade_out", "curve"] {
        assert_eq!(audio[field], faded[0][field]);
    }

    run(&["audio", "crossfade", "c2", "1"]);
    let joined = list();
    assert_eq!(joined[1]["crossfade"], 1.0);
    assert_eq!(joined[1]["crossfade_active"], true);
    let text = String::from_utf8(run(&["clip", "list"])).unwrap();
    for label in ["fade in 1b", "fade out 1b", "crossfade 1b"] {
        assert!(text.contains(label), "{text}");
    }
    let crossed = measure()["rms_dbfs"].as_f64().unwrap();
    assert!((crossed - hard).abs() > 0.5);

    run(&["clip", "move", "c2", "3"]);
    assert_eq!(list()[1]["crossfade_active"], false);
    assert_eq!(list()[1]["crossfade"], 1.0);
    run(&["undo"]);
    assert_eq!(list(), joined);
    run(&["audio", "crossfade", "c2", "0"]);
    assert_eq!(list(), faded);
    run(&["undo"]);
    assert_eq!(list(), joined);
    run(&["undo"]);
    assert_eq!(list(), faded);
    run(&["undo"]);
    assert_eq!(list()[0]["fade_in"], 0.0);
    assert_eq!(list()[0]["fade_out"], 0.0);
    assert_eq!(list()[0]["curve"], "equal_power");
}
