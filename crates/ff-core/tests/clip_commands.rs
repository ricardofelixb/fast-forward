//! Clip edits through the command registry and document history.
#![forbid(unsafe_code)]

use ff_core::{Command, CommandError, Document, Outcome, Project};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn track() -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &[]).expect("fixture can add a track");
    doc
}

#[test]
fn an_empty_clip_has_a_stable_id_through_undo_and_redo() {
    let mut doc = track();
    let depth = doc.history_depths().0;
    let reply = edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    assert_eq!(
        serde_json::to_value(reply).unwrap(),
        serde_json::json!({"clip": "c1"})
    );
    let [clip] = doc.project().tracks()[0].clips() else {
        panic!("expected one clip");
    };
    assert_eq!(clip.id(), "c1");
    assert_eq!(clip.start(), "8".parse().unwrap());
    assert_eq!(clip.end(), "12".parse().unwrap());
    assert!(clip.notes().is_empty());
    let mut json = Vec::new();
    doc.project().write_json(&mut json, None).unwrap();
    let project: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(project["next_id"]["clip"], 2);
    assert_eq!(doc.history_depths(), (depth + 1, 0));
    let added = doc.project().clone();
    doc.undo().unwrap();
    assert!(doc.project().tracks()[0].clips().is_empty());
    doc.redo().unwrap();
    assert_eq!(doc.project(), &added);
}
