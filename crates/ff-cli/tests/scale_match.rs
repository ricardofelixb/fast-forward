//! Explicit key matching of audio clips on disk and in live sessions.
#![forbid(unsafe_code)]

use std::{path::Path, process::Output};

use serde_json::Value;

#[path = "support/live.rs"]
mod live;
#[path = "support/tones.rs"]
mod tones;

const EM: &[&[u8]] = &[&[52, 59, 67], &[57, 60, 64], &[59, 62, 66], &[52, 59, 67]];

fn run(root: &Path, line: &str) -> Output {
    let args: Vec<_> = ["-p", "song.ffp"]
        .into_iter()
        .chain(line.split_whitespace())
        .chain(["--json"])
        .collect();
    live::run(root, &args)
}

fn reply(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON reply")
}

fn seed(root: &Path, cents: f64) {
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    tones::write_chords_wav(&dir.join("loop.wav"), EM, 1.0, 48_000, cents);
    reply(&run(root, "audio import loop.wav"));
}

#[test]
fn matches_detuned_e_minor_to_d_and_detection_hears_it() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, 15.0);
    reply(&run(root, "scale set D minor"));
    let matched = reply(&run(root, "scale match c1"));
    assert_eq!(matched["clip"], "c1");
    assert_eq!(matched["detected"]["name"], "E minor");
    assert_eq!(matched["target_root"], "D");
    let delta = matched["delta_cents"].as_i64().unwrap();
    assert!((delta + 215).abs() <= 5, "{matched}");
    assert_eq!(matched["pitch_cents"], delta);
    let heard = reply(&run(root, "scale detect c1"));
    assert_eq!(heard["name"], "D minor");
    assert!(
        heard["tuning_cents"].as_i64().unwrap().abs() <= 5,
        "{heard}"
    );
}
