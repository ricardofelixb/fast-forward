//! The on-disk project format.

use std::fs;

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};
use tempfile::tempdir;

#[test]
fn saved_projects_round_trip_and_keep_allocating_ids() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: Some("lead".into()),
        patch: None,
        audio: false,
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
    assert_eq!(json["format_version"], 2);
    let order = json["tracks"][0]["clips"][0]["notes"]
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
        audio: false,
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

fn v2() -> Value {
    json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "master": {"volume_db": 0.0, "limiter": true},
        "tracks": [
            {"id":"t1", "name":"lead", "kind":"notes", "volume_db":0, "muted":false, "pan":0.0, "soloed":false, "sends":[], "clips":[
                {"id":"c1", "start":4, "length":16, "loops":1, "audio":null, "notes":[
                    {"id":"n2", "pitch":64, "start":17.5, "length":1, "vel":100},
                    {"id":"n1", "pitch":60, "start":5, "length":1, "vel":100}
                ]}
            ]},
            {"id":"t2", "name":"empty", "kind":"notes", "volume_db":0, "muted":false, "pan":0.0, "soloed":false, "sends":[], "clips":[]}
        ],
        "returns": [],
        "next_id": {"track":3,"note":3,"clip":3,"return":1}
    })
}

#[test]
fn master_is_required_and_its_volume_must_be_valid() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let mut input = v2();
    input["master"]["volume_db"] = json!(9.0);
    fs::write(&path, input.to_string()).unwrap();
    assert_eq!(
        Project::load(&path).unwrap_err().to_string(),
        "invalid project: master volume must be from -60 to 6 dB"
    );
    input.as_object_mut().unwrap().remove("master");
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("missing field `master`")
    );
}

#[test]
fn rejects_bad_note_data() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    for (field, value) in [("length", 0), ("start", -1), ("vel", 0)] {
        let mut input = v2();
        input["tracks"][0]["clips"][0]["notes"][0][field] = json!(value);
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(
            Project::load(&path).unwrap_err().to_string(),
            "invalid project: note has an invalid start, length, or velocity"
        );
    }
}

#[test]
fn v2_rejects_bad_windows_and_checks_clip_ids_across_tracks() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let base = v2();
    fs::write(&path, base.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    assert_eq!(project.tracks()[0].notes()[0].id(), "n1");

    let mut outside = base.clone();
    outside["tracks"][0]["clips"][0]["length"] = json!(1);
    let mut overlap = base.clone();
    overlap["tracks"][0]["clips"]
        .as_array_mut()
        .unwrap()
        .insert(
            0,
            json!({"id":"c2", "start":8, "length":4, "loops":1, "audio":null, "notes":[]}),
        );
    let mut duplicate = base;
    duplicate["tracks"][1]["clips"] =
        json!([{"id":"c1", "start":0, "length":4, "loops":1, "audio":null, "notes":[]}]);
    for (input, error) in [
        (outside, "note starts outside its clip"),
        (overlap, "clips overlap on a track"),
        (
            duplicate,
            "duplicate or invalid ID, or inconsistent next ID counter",
        ),
    ] {
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(
            Project::load(&path).unwrap_err().to_string(),
            format!("invalid project: {error}")
        );
    }
}

#[test]
fn projects_with_the_original_loop_key_still_load() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    fs::write(
        &path,
        r#"{
        "format":"fast-forward", "format_version":2, "name":"song", "tempo":120,
        "loop":{"enabled":true,"start":0,"end":4}, "master":{"volume_db":0.0,"limiter":true},
        "tracks":[], "returns":[], "next_id":{"track":1,"note":1,"clip":1,"return":1}
    }"#,
    )
    .unwrap();
    let project = Project::load(&path).unwrap();
    assert!(project.loop_region().enabled());
    assert_eq!(project.loop_region().end(), "4".parse().unwrap());
}

#[test]
fn foreign_and_unsupported_files_are_reported_before_decoding_the_project() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for (data, error) in [
        (
            r#"{"format":"another-app","format_version":1}"#,
            "not a Fast Forward project",
        ),
        (
            r#"{"format":"fast-forward","format_version":1}"#,
            "unsupported project format version 1; expected 2",
        ),
        (
            r#"{"format":"fast-forward","format_version":3}"#,
            "unsupported project format version 3; expected 2",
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
