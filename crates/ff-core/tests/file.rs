//! The on-disk project format.

use std::fs;

use ff_core::{Command, Document, Project};
use serde_json::Value;
use tempfile::tempdir;

#[test]
fn saved_projects_round_trip_and_keep_allocating_ids() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: Some("lead".into()),
        patch: None,
    })
    .unwrap();
    for (pitch, start) in [
        ("C4", "1"),
        ("G4", "0.501"),
        ("C4", "0.501"),
        ("C4", "0.501"),
    ] {
        doc.execute(Command::NoteAdd {
            track: "t1".into(),
            pitch: pitch.parse().unwrap(),
            start: start.parse().unwrap(),
            length: "1".parse().unwrap(),
            vel: 100,
        })
        .unwrap();
    }
    doc.project().save(&path).unwrap();
    let saved = fs::read(&path).unwrap();
    let json: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(json["format"], "fast-forward");
    assert_eq!(json["format_version"], 1);
    let order = json["tracks"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(order, ["n3", "n4", "n2", "n1"]);

    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), saved);
    let mut doc = Document::new(project);
    doc.execute(Command::TrackAdd {
        name: None,
        patch: None,
    })
    .unwrap();
    assert_eq!(doc.project().tracks()[1].id(), "t2");
    doc.execute(Command::NoteAdd {
        track: "t2".into(),
        pitch: "C4".parse().unwrap(),
        start: "0".parse().unwrap(),
        length: "1".parse().unwrap(),
        vel: 100,
    })
    .unwrap();
    assert_eq!(doc.project().tracks()[1].notes()[0].id(), "n5");
}

#[test]
fn projects_with_the_original_loop_key_still_load() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    fs::write(
        &path,
        r#"{
        "format":"fast-forward", "format_version":1, "name":"song", "tempo":120,
        "loop":{"enabled":true,"start":0,"end":4}, "tracks":[], "next_id":{"track":1,"note":1}
    }"#,
    )
    .unwrap();
    let project = Project::load(&path).unwrap();
    assert!(project.loop_region().enabled());
    assert_eq!(project.loop_region().end(), "4".parse().unwrap());
}

#[test]
fn foreign_and_future_files_are_reported_before_decoding_the_project() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for (data, error) in [
        (
            r#"{"format":"another-app","format_version":1}"#,
            "not a Fast Forward project",
        ),
        (
            r#"{"format":"fast-forward","format_version":2}"#,
            "unsupported project format version 2",
        ),
    ] {
        fs::write(&path, data).unwrap();
        assert!(
            Project::load(&path)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }
}
