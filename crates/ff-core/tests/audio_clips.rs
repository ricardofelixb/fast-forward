//! Audio and note clips share the project file format.

use std::{fs, path::Path};

use ff_core::{Command, CommandError, Document, Outcome, Project};
use serde_json::{Value, json};
use tempfile::tempdir;

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn audio_value() -> Value {
    json!({"file":"audio/kick.wav","seconds":1.5,"offset":0.25,"gain_db":-3.0})
}

fn song() -> Value {
    json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "tracks": [
            {"id":"t1","name":"lead","kind":"notes","volume_db":0,"muted":false,"pan":0.0,"soloed":false,"patch":"init",
             "clips":[{"id":"c1","start":0,"length":4,"loops":1,"audio":null,"notes":[]}]},
            {"id":"t2","name":"drums","kind":"audio","volume_db":0,"muted":false,"pan":0.0,"soloed":false,"patch":"init",
             "clips":[{"id":"c2","start":0,"length":4,"loops":1,"audio":audio_value(),"notes":[]}]}
        ],
        "next_id": {"track":3,"note":2,"clip":3}
    })
}

fn write(path: &Path, project: &Value) {
    fs::write(path, project.to_string()).expect("write test project");
}

#[test]
fn saves_required_fields_on_tracks_and_clips_in_order() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &["lead"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "0", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "8", "1"]).unwrap();
    doc.project().save(&path).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"name\": \"lead\",\n      \"kind\": \"notes\","));
    assert_eq!(
        saved
            .matches("\"loops\": 1,\n          \"audio\": null,")
            .count(),
        2
    );
}

#[test]
fn audio_clips_round_trip_without_reading_the_referenced_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    write(&path, &song());
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][1]["kind"], "audio");
    assert_eq!(saved["tracks"][1]["clips"][0]["audio"], audio_value());
    assert_eq!(project, Project::load(&path).unwrap());
}

#[test]
fn loading_requires_kind_and_audio_keys() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    write(&path, &song());
    Project::load(&path).unwrap().save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (pointer, field) in [("/tracks/0", "kind"), ("/tracks/0/clips/0", "audio")] {
        let mut input = saved.clone();
        input
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.contains(&format!("missing field `{field}`")),
            "{error}"
        );
    }
}

#[test]
fn loading_rejects_audio_data_on_the_wrong_track_or_out_of_range() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for (pointer, value, clip) in [
        ("/tracks/0/clips/0/audio", audio_value(), "c1"),
        ("/tracks/1/clips/0/audio", Value::Null, "c2"),
        (
            "/tracks/1/clips/0/notes",
            json!([{"id":"n1","pitch":60,"start":0,"length":1,"vel":100}]),
            "c2",
        ),
    ] {
        let mut input = song();
        *input.pointer_mut(pointer).unwrap() = value;
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("invalid project: clip {clip} ")),
            "{error}"
        );
    }
    for (field, value) in [
        ("file", json!("/kick.wav")),
        ("file", json!("audio/../kick.wav")),
        ("file", json!("")),
        ("file", json!("é".repeat(128))),
        ("seconds", json!(0)),
        ("seconds", json!(-1)),
        ("offset", json!(-0.01)),
        ("offset", json!(1.5)),
        ("gain_db", json!(-60.01)),
        ("gain_db", json!(12.01)),
    ] {
        let mut input = song();
        input["tracks"][1]["clips"][0]["audio"][field] = value;
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.starts_with("invalid project: clip c2 "),
            "{field}: {error}"
        );
    }
}
