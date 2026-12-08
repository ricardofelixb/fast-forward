//! Mixer strip edits and project files.

use std::fs;

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};
use tempfile::tempdir;

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("song"));
    for name in ["lead", "bass"] {
        doc.execute(Command::parse_text("track add", &[name]).expect("valid track"))
            .expect("add fixture track");
    }
    doc
}

#[test]
fn pan_validates_and_round_trips_through_undo() {
    let mut doc = fixture();
    let pan = |doc: &Document| {
        serde_json::to_value(doc.project()).expect("serializable")["tracks"][0]["pan"].clone()
    };
    doc.execute(Command::parse_text("track pan", &["t1", "-0.3"]).unwrap())
        .unwrap();
    assert_eq!(pan(&doc), json!(-0.3));
    let depths = doc.history_depths();
    let invalid = Command::parse_text("track pan", &["t1", "1.5"]).unwrap_err();
    assert_eq!(invalid.code(), "invalid_pan");
    assert_eq!(doc.history_depths(), depths);
    assert_eq!(pan(&doc), json!(-0.3));
    doc.undo().unwrap();
    assert_eq!(pan(&doc), json!(0.0));
    doc.redo().unwrap();
    assert_eq!(pan(&doc), json!(-0.3));
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

#[test]
fn solo_overrides_mute_and_a_batch_is_one_undo_step() {
    let mut doc = fixture();
    let audible = |doc: &Document| {
        let project = doc.project();
        project
            .tracks()
            .iter()
            .map(|track| project.audible(track))
            .collect::<Vec<_>>()
    };
    assert!(!doc.project().any_soloed());
    assert_eq!(audible(&doc), [true, true]);
    edit(&mut doc, "track mute", &["t1", "on"]);
    assert_eq!(audible(&doc), [false, true]);
    edit(&mut doc, "track solo", &["t1"]);
    assert!(doc.project().any_soloed());
    assert_eq!(audible(&doc), [true, false]);
    edit(&mut doc, "track solo", &["t1"]);
    assert!(!doc.project().any_soloed());
    assert_eq!(audible(&doc), [false, true]);

    for _ in 0..2 {
        edit(&mut doc, "track solo", &["t1", "on"]);
        assert!(doc.project().tracks()[0].soloed());
    }
    edit(&mut doc, "track solo", &["t1", "off"]);
    let depths = doc.history_depths();
    doc.execute_batch(
        ["t1", "t2"]
            .into_iter()
            .map(|id| Command::parse_text("track solo", &[id]).unwrap())
            .collect(),
    )
    .unwrap();
    assert_eq!(audible(&doc), [true, true]);
    assert!(doc.project().tracks().iter().all(|track| track.soloed()));
    assert_eq!(doc.history_depths(), (depths.0 + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.history_depths(), (depths.0, 1));
    assert!(!doc.project().any_soloed());
    assert_eq!(audible(&doc), [false, true]);
    doc.redo().unwrap();
    assert_eq!(audible(&doc), [true, true]);
}

#[test]
fn master_has_defaults_and_its_edits_are_undoable() {
    let mut doc = fixture();
    let master = |doc: &Document| serde_json::to_value(doc.project()).unwrap()["master"].clone();
    let defaults = json!({"volume_db": 0.0, "limiter": true, "limiter_gain_db": 0.0});
    assert_eq!(master(&doc), defaults);
    let invalid = Command::parse_text("master volume", &["9"]).unwrap_err();
    assert_eq!(invalid.code(), "invalid_volume");
    for invalid in ["-0.1", "18.1", "NaN"] {
        assert!(Command::parse_text("master limiter", &["--gain-db", invalid]).is_err());
    }
    assert!(
        doc.execute(Command::MasterLimiter {
            on: Some(false),
            gain_db: Some(19.0)
        })
        .is_err()
    );
    assert_eq!(master(&doc), defaults);
    edit(&mut doc, "master volume", &["-3"]);
    edit(&mut doc, "master limiter", &["off", "--gain-db", "18"]);
    assert_eq!(
        master(&doc),
        json!({"volume_db": -3.0, "limiter": false, "limiter_gain_db": 18.0})
    );
    edit(&mut doc, "master limiter", &[]);
    assert_eq!(master(&doc)["limiter"], true);
    doc.undo().unwrap();
    assert_eq!(master(&doc)["limiter"], false);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(master(&doc), defaults);
}

#[test]
fn project_files_round_trip_limiter_drive_and_default_it_for_older_files() {
    let mut doc = fixture();
    edit(&mut doc, "master limiter", &["--gain-db", "12"]);
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    assert_eq!(&Project::load(&path).unwrap(), doc.project());
    let mut saved: Value = serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
    saved["master"]["limiter_gain_db"] = json!(19.0);
    fs::write(&path, saved.to_string()).unwrap();
    assert!(Project::load(&path).is_err());
    saved["master"]
        .as_object_mut()
        .unwrap()
        .remove("limiter_gain_db");
    fs::write(&path, saved.to_string()).unwrap();
    assert_eq!(
        Project::load(&path)
            .unwrap()
            .master()
            .limiter_gain_db
            .to_bits(),
        0.0_f64.to_bits()
    );
}

#[test]
fn project_files_require_valid_pan_and_solo_and_always_save_both() {
    let mut doc = fixture();
    edit(&mut doc, "track pan", &["t1", "-0.3"]);
    edit(&mut doc, "track solo", &["t1"]);
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    assert_eq!(&Project::load(&path).unwrap(), doc.project());
    let saved: Value = serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["pan"], json!(-0.3));
    assert_eq!(saved["tracks"][0]["soloed"], json!(true));
    assert_eq!(saved["tracks"][1]["pan"], json!(0.0));
    assert_eq!(saved["tracks"][1]["soloed"], json!(false));

    let mut invalid = saved.clone();
    invalid["tracks"][0]["pan"] = json!(2);
    fs::write(&path, invalid.to_string()).unwrap();
    assert_eq!(
        Project::load(&path).unwrap_err().to_string(),
        "invalid project: track pan must be from -1 to 1"
    );
    for field in ["pan", "soloed"] {
        let mut missing = saved.clone();
        missing["tracks"][0].as_object_mut().unwrap().remove(field);
        fs::write(&path, missing.to_string()).unwrap();
        assert!(
            Project::load(&path)
                .unwrap_err()
                .to_string()
                .contains(&format!("missing field `{field}`"))
        );
    }
}
