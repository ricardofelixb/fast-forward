//! A measured tune must be prepared before it enters document history.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project};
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
