//! The edit API and its wire representation.

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};

#[test]
fn commands_apply_and_report_outcomes() {
    let mut doc = Document::new(Project::new("song"));
    for (cmd, expected) in [
        (
            json!({"cmd":"track add","args":{"name":"lead"}}),
            json!({"track":"t1"}),
        ),
        (
            json!({"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0.5,"length":1}}),
            json!({"note":"n1"}),
        ),
        (
            json!({"cmd":"tempo set","args":{"bpm":100}}),
            json!({"tempo":100.0}),
        ),
    ] {
        let cmd: Command = serde_json::from_value(cmd).unwrap();
        let outcome = doc.execute(cmd).unwrap();
        assert_eq!(serde_json::to_value(outcome).unwrap(), expected);
    }
    let track = &doc.project().tracks()[0];
    assert_eq!(track.name(), "lead");
    assert_eq!(track.notes()[0].vel(), 100);
    assert_eq!(doc.project().tempo(), 100.0);
    assert_eq!(doc.revision(), 3);
}

#[test]
fn invalid_edits_leave_the_document_unchanged() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: Some("lead".into()),
        patch: None,
        audio: false,
        position: None,
    })
    .unwrap();
    let before = serde_json::to_value(doc.project()).unwrap();
    for (field, value, code) in [
        ("track", json!("t9"), "unknown_track"),
        ("start", json!(-0.25), "invalid_start"),
        ("length", json!(0), "invalid_length"),
        ("vel", json!(0), "invalid_velocity"),
        ("vel", json!(128), "invalid_velocity"),
    ] {
        let mut args = json!({"track":"t1","pitch":60,"start":0,"length":1});
        args[field] = value;
        let cmd = Command::NoteAdd {
            track: args["track"].as_str().unwrap().into(),
            pitch: "C4".parse().unwrap(),
            start: serde_json::from_value(args["start"].clone()).unwrap(),
            length: serde_json::from_value(args["length"].clone()).unwrap(),
            vel: args["vel"]
                .as_u64()
                .map_or(100, |vel| u8::try_from(vel).unwrap()),
        };
        let error = doc.execute(cmd).unwrap_err();
        assert_eq!(error.code(), code);
        assert_ne!(error.hint(), "");
        if field == "track" {
            assert_eq!(
                error.to_string(),
                "track \"t9\" does not exist. Tracks: t1 (lead)."
            );
        }
    }
    for bpm in [19.0, 401.0, f64::NAN] {
        let error = doc.execute(Command::TempoSet { bpm }).unwrap_err();
        assert_eq!(error.code(), "invalid_tempo");
    }
    for invalid in [json!(128), json!("H9")] {
        assert!(
            serde_json::from_value::<Command>(
                json!({"cmd":"note add","args":{"track":"t1","pitch":invalid,"start":0,"length":1}})
            )
            .is_err()
        );
    }
    assert_eq!(serde_json::to_value(doc.project()).unwrap(), before);
    assert_eq!(doc.revision(), 1);
}

#[test]
fn note_command_serializes_to_the_tagged_wire_form() {
    let cmd = Command::NoteAdd {
        track: "t1".into(),
        pitch: "C4".parse().unwrap(),
        start: "0.5".parse().unwrap(),
        length: "0.25".parse().unwrap(),
        vel: 90,
    };
    let wire: Value = serde_json::to_value(cmd).unwrap();
    assert_eq!(
        wire,
        json!({"cmd":"note add","args":{"track":"t1","pitch":60,"start":0.5,"length":0.25,"vel":90}})
    );
}
