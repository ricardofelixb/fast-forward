//! Track IDs are positional, while track contents and references follow the track.

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Value {
    let command = Command::parse_text(name, args).expect("parse edit");
    serde_json::to_value(doc.execute(command).expect("apply edit")).expect("serialize reply")
}

fn tracks(project: &Project) -> Vec<(&str, &str)> {
    project
        .tracks()
        .iter()
        .map(|track| (track.id(), track.name()))
        .collect()
}

#[test]
fn moving_a_track_renumbers_a_gapped_file_and_undo_restores_it() {
    let mut doc = Document::new(Project::new("tracks"));
    for name in ["bass", "lead", "kick"] {
        edit(&mut doc, "track add", &[name]);
    }
    edit(&mut doc, "return add", &["verb"]);
    edit(&mut doc, "send set", &["t3", "r1", "-12"]);
    edit(&mut doc, "automation set", &["t3", "volume", "4", "-6"]);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    edit(
        &mut doc,
        "track insert compressor",
        &["t1", "i1", "--detector", "t3"],
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gaps.ffp");
    doc.project().save(&path).unwrap();
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    saved["tracks"][2]["id"] = json!("t47");
    saved["tracks"][0]["inserts"][0]["detector"] = json!("t47");
    saved["next_id"]["track"] = json!(51);
    std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    let before = Project::load(&path).unwrap();
    let kick = &before.tracks()[2];
    let mut doc = Document::new(before.clone());
    assert_eq!(
        tracks(doc.project()),
        [("t1", "bass"), ("t2", "lead"), ("t47", "kick")]
    );
    edit(&mut doc, "track move", &["t47", "3"]); // Already there, so keep the gap.
    assert_eq!(doc.history_depths(), (0, 0));

    edit(&mut doc, "track move", &["t47", "1"]);
    let moved = doc.project();
    assert_eq!(
        tracks(moved),
        [("t1", "kick"), ("t2", "bass"), ("t3", "lead")]
    );
    let saved = serde_json::to_value(moved).unwrap();
    assert_eq!(saved["tracks"][1]["inserts"][0]["detector"], "t1");
    assert_eq!(moved.tracks()[0].sends(), kick.sends());
    assert_eq!(moved.tracks()[0].automation(), kick.automation());
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn inserting_and_removing_tracks_rewrites_detectors_without_retargeting() {
    let mut doc = Document::new(Project::new("tracks"));
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "track add", &["kick"]);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    edit(
        &mut doc,
        "track insert compressor",
        &["t1", "i1", "--detector", "t2"],
    );

    assert_eq!(
        edit(&mut doc, "track add", &["lead", "--position", "2"]),
        json!({"track": "t2"})
    );
    assert_eq!(
        tracks(doc.project()),
        [("t1", "bass"), ("t2", "lead"), ("t3", "kick")]
    );
    let detector = |doc: &Document| {
        serde_json::to_value(doc.project()).expect("serialize project")["tracks"][0]["inserts"][0]["detector"].clone()
    };
    assert_eq!(detector(&doc), "t3");
    edit(&mut doc, "track remove", &["t2"]);
    assert_eq!(detector(&doc), "t2");
    edit(&mut doc, "track add", &["other"]);
    edit(&mut doc, "track remove", &["t2"]);
    assert_eq!(tracks(doc.project()), [("t1", "bass"), ("t2", "other")]);
    assert_eq!(detector(&doc), "internal");
}
