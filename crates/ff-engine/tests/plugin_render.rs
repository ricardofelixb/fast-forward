//! Saved instruments through the same WAV and measurement queries used by clients.
#![forbid(unsafe_code)]

use std::{fs, path::Path};

use ff_core::{Command, Project};
use ff_engine::query;
use serde_json::Value;
use tempfile::tempdir;

fn fixture(dir: &Path) -> (Project, Value) {
    let text = include_str!("fixtures/plugin-track.ffp");
    let path = dir.join("song.ffp");
    fs::write(&path, text).unwrap();
    (
        Project::load(&path).unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

fn execute(project: &Project, name: &str, args: &[&str]) -> anyhow::Result<Value> {
    query::execute(project, None, 0, &Command::parse_text(name, args).unwrap())
}

#[test]
fn missing_instrument_names_the_track_and_does_not_replace_the_wav() {
    let dir = tempdir().unwrap();
    let (project, mut wire) = fixture(dir.path());
    assert_eq!(
        execute(&project, "state", &[]).unwrap()["tracks"][1]["patch"]["clap_id"],
        "ff.fixture.missing"
    );
    // Replace the other sound with a native patch, and make the missing instrument audible.
    wire["tracks"][0]["patch"] = Value::from("factory:lead");
    wire["tracks"][1]["muted"] = Value::from(false);
    let path = dir.path().join("song.ffp");
    fs::write(&path, wire.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    assert!(execute(&project, "measure", &["--track", "t1"]).is_ok());
    let destination = dir.path().join("keep.wav");
    fs::write(&destination, b"keep me").unwrap();
    let result = execute(&project, "render", &[destination.to_str().unwrap()]);
    let Err(error) = result else {
        panic!("render of missing CLAP instrument succeeded")
    };
    assert!(format!("{error:#}").contains("t2"));
    assert!(format!("{error:#}").contains("ff.fixture.missing"));
    assert_eq!(fs::read(&destination).unwrap(), b"keep me");
    assert!(execute(&project, "measure", &[]).is_err());
}
