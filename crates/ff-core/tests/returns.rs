//! Tests for return strips and sends in project files and document edits.

use std::{fs, path::Path};

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};

fn write_project(path: &Path, project: &Value) {
    fs::write(
        path,
        serde_json::to_vec(project).expect("serialize test project"),
    )
    .expect("write test project");
}

fn project_data(path: &Path) -> Value {
    let mut doc = Document::new(Project::new("mix"));
    doc.execute(Command::parse_text("track add", &["lead"]).expect("parse track add"))
        .expect("add a track");
    doc.project().save(path).expect("save test project");
    project_data_from_disk(path)
}

#[test]
fn mixer_fields_are_written_and_required() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.ffp");
    let saved = project_data(&path);
    assert_eq!(saved["returns"], json!([]));
    assert_eq!(saved["tracks"][0]["sends"], json!([]));
    assert_eq!(saved["next_id"]["return"], 1);
    for (pointer, field) in [
        ("", "returns"),
        ("/tracks/0", "sends"),
        ("/next_id", "return"),
    ] {
        let mut data = saved.clone();
        data.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        write_project(&path, &data);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.contains(&format!("missing field `{field}`")),
            "{error}"
        );
    }
}

#[test]
fn return_and_send_validation_names_the_bad_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.ffp");
    let mut data = project_data(&path);
    data["returns"] = json!([{
        "id": "r1", "name": "verb", "volume_db": 0, "pan": 0, "muted": false,
        "effects": [{"id": "reverb1", "kind": "reverb", "params": {"mix": 1.0}}]
    }]);
    data["tracks"][0]["sends"] = json!([{"return": "r1", "level_db": -12}]);
    data["next_id"]["return"] = json!(2);
    for (pointer, replacement, id) in [
        ("/tracks/0/sends/0/return", json!("r9"), "r9"),
        ("/tracks/0/sends/0/level_db", json!(-61), "r1"),
        (
            "/tracks/0/sends",
            json!([{"return": "r1", "level_db": -12}, {"return": "r1", "level_db": -6}]),
            "r1",
        ),
        ("/returns/0/effects/0/kind", json!("osc"), "reverb1"),
        ("/returns/0/id", json!("r2"), "r2"),
        ("/returns/0/id", json!("r01"), "r01"),
        ("/returns/0/pan", json!(2), "r1"),
        ("/returns/0/volume_db", json!(7), "r1"),
    ] {
        let mut broken = data.clone();
        *broken.pointer_mut(pointer).unwrap() = replacement;
        write_project(&path, &broken);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(error.contains(id), "{pointer}: {error}");
    }
    write_project(&path, &data);
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);
    let saved = project_data_from_disk(&path);
    assert_eq!(saved["returns"][0]["effects"][0]["params"]["mix"], 1.0);
    assert_eq!(saved["tracks"][0]["sends"][0]["return"], "r1");
}

fn project_data_from_disk(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read test project")).expect("read project JSON")
}
