//! Measure a filter sweep in a saved project without a live session.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

use serde_json::Value;
use tempfile::tempdir;

fn run(dir: &Path, args: &str) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(["-p", "song.ffp"])
        .args(args.split_whitespace())
        .output()
        .expect("ff starts");
    assert!(
        output.status.success(),
        "{args}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn centroid(dir: &Path, range: &str) -> f64 {
    serde_json::from_slice::<Value>(&run(
        dir,
        &format!("measure --track t1 {range} --tail 0 --json"),
    ))
    .expect("measurement JSON")["centroid_hz"]
        .as_f64()
        .expect("the track has sound")
}

#[path = "support/project.rs"]
mod fixture;

#[test]
fn a_sweep_changes_only_the_automated_tracks_measurement() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    fixture::save_empty(&dir.join("song.ffp"));
    for args in [
        "tempo set 120",
        "patch new shared --from init",
        "track add lead --patch shared",
        "track add bass --patch shared",
        "clip add t1 0 4",
        "clip loop c1 8",
        "note add t1 C3 0 3",
        "clip add t2 0 4",
        "clip loop c2 8",
        "note add t2 G3 0 3",
    ] {
        run(dir, args);
    }
    let other = "measure --track t2 --json";
    let patch = "patch show shared --json";
    let original = (run(dir, other), run(dir, patch));
    run(dir, "automation set t1 filter1.cutoff 0 200");
    run(dir, "automation set t1 filter1.cutoff 32 8000");
    let first = "--from 0 --to 4";
    let last = "--from 28 --to 32";
    let (dark, bright) = (centroid(dir, first), centroid(dir, last));
    assert!(bright > dark, "last bar {bright} Hz, first bar {dark} Hz");
    assert_eq!((run(dir, other), run(dir, patch)), original);

    run(dir, "automation enable t1 filter1.cutoff off");
    assert!((centroid(dir, first) - centroid(dir, last)).abs() < 1e-9);
}
