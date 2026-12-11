//! Song scale persistence, pitch classes and edits.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project};

#[test]
fn setting_the_scale_is_one_undo_step() {
    let mut doc = Document::new(Project::new("scale"));
    let command = Command::parse_text("scale set", &["D", "minor"]).unwrap();
    doc.execute(command).unwrap();
    let set = serde_json::to_value(doc.project()).unwrap();
    assert_eq!(
        set["scale"],
        serde_json::json!({"root": "D", "mode": "minor"})
    );
    assert_eq!(doc.history_depths(), (1, 0));
    doc.undo().unwrap();
    assert!(
        serde_json::to_value(doc.project())
            .unwrap()
            .get("scale")
            .is_none()
    );
}
