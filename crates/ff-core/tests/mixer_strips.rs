//! Mixer strip edits and project files.

use ff_core::{Command, Document, Project};
use serde_json::json;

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
