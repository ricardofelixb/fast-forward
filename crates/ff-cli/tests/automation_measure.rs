//! Measure and render a fade on a saved project with no running session.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

use hound::WavReader;
use serde_json::Value;
use tempfile::tempdir;

fn run(dir: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["-p", "song.ffp", "--json"])
        .args(args)
        .output()
        .expect("ff starts");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("ff writes JSON")
}

#[test]
fn an_offline_fade_spans_the_repeats_in_measure_and_wav() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    for args in [
        &["project", "new", "song.ffp"][..],
        &["tempo", "set", "120"],
        &["track", "add", "lead"],
        &["clip", "add", "t1", "0", "4"],
        &["clip", "loop", "c1", "8"],
        &["note", "add", "t1", "C4", "0", "3"],
        &["automation", "set", "t1", "volume", "0", "0"],
        &["automation", "set", "t1", "volume", "32", "-60"],
    ] {
        run(dir, args);
    }
    let rms = |bar: u8| {
        run(
            dir,
            &[
                "measure",
                "--track",
                "t1",
                "--from",
                &(bar * 4).to_string(),
                "--to",
                &((bar + 1) * 4).to_string(),
                "--tail",
                "0",
            ],
        )["rms_dbfs"]
            .as_f64()
            .expect("every bar has sound")
    };
    let bars = (0..8).map(rms).collect::<Vec<_>>();
    assert!(bars[0] - bars[7] >= 40.0, "bar RMS: {bars:?}");
    assert!(
        bars.windows(2).all(|pair| pair[1] < pair[0]),
        "bar RMS: {bars:?}"
    );

    run(dir, &["render", "out.wav"]);
    let reply = run(dir, &["measure"]);
    let mut wav = WavReader::open(dir.join("out.wav")).unwrap();
    let samples: Vec<f32> = wav.samples().collect::<Result<_, _>>().unwrap();
    let expected = serde_json::to_value(ff_dsp::measure(&samples, wav.spec().sample_rate)).unwrap();
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(&reply[key], value, "{key}");
    }

    run(dir, &["automation", "clear", "t1", "volume"]);
    assert!((rms(0) - rms(7)).abs() < 1e-9);
}
