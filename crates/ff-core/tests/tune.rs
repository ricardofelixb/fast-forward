//! A measured tune must be prepared before it enters document history.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, PreparedTune, Project, TuneSetting};
use serde_json::json;

#[test]
fn rejects_unprepared_tuning_and_does_not_accept_prepared_data_on_the_wire() {
    let command = Command::parse_text("tune set", &["c1", "--to", "G1"]).unwrap();
    let mut doc = Document::new(Project::new("tune"));
    let before = doc.project().clone();
    assert_eq!(doc.execute(command).unwrap_err().code(), "invalid_command");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (0, 0));
    let forged =
        json!({"cmd": "tune set", "args": {"target": "c1", "resolved": {"pitch_cents": 1200}}});
    assert!(serde_json::from_value::<Command>(forged).is_err());
}

#[test]
fn sampler_tune_preserves_graph_and_notes_across_history() {
    let mut doc = Document::new(Project::new("tune"));
    for (name, args) in [
        ("patch new", &["hit"][..]),
        ("block add", &["hit", "sampler"]),
        ("cable add", &["hit", "sampler1.out", "out.in"]),
        ("track add", &["Bass", "--patch", "hit"]),
        ("note add", &["t1", "C4", "0", "1"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let before = doc.project().clone();
    let mut expected = Document::new(before.clone());
    expected
        .execute(Command::parse_text("block set", &["hit", "sampler1.key", "57"]).unwrap())
        .unwrap();
    doc.execute(Command::TuneSet {
        target: "t1".into(),
        pad: None,
        to: "C2".into(),
        resolved: Some(PreparedTune {
            from_hz: 55.0,
            to_note: "C2".into(),
            delta_cents: 300,
            setting: TuneSetting::Sampler {
                patch: "hit".into(),
                block: "sampler1".into(),
                sampler_key: "57".parse().unwrap(),
            },
        }),
    })
    .unwrap();
    assert_eq!(doc.project(), expected.project());
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();
    assert_eq!(doc.project(), expected.project());
}
