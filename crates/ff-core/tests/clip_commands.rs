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

#[test]
fn clip_add_accepts_touching_windows_and_rejects_overlap_without_spending_an_id() {
    let mut doc = track();
    edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    let before = doc.project().clone();
    let depth = doc.history_depths();
    for args in [["t1", "10", "4"], ["t1", "6", "4"], ["t1", "8", "4"]] {
        let error = edit(&mut doc, "clip add", &args).unwrap_err();
        assert_eq!(error.code(), "clip_overlap");
        assert_eq!(
            error.message(),
            "clip c2 would overlap c1 (beats 8 to 12) on t1."
        );
        assert_eq!(error.hint(), "Move or remove c1, or choose another start.");
    }
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), depth);

    edit(&mut doc, "clip add", &["t1", "12", "4"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "4", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "9", "1"]).unwrap();
    let clips = doc.project().tracks()[0].clips();
    assert_eq!(
        clips.iter().map(ff_core::Clip::id).collect::<Vec<_>>(),
        ["c3", "c1", "c2"]
    );
    assert_eq!(clips[1].notes()[0].id(), "n1");
}

#[test]
fn clip_arguments_report_the_wrong_value() {
    let mut doc = track();
    for (args, code) in [
        (["t1", "-1", "4"], "invalid_start"),
        (["t1", "x1", "4"], "invalid_start"),
        (["t1", "0", "0"], "invalid_length"),
        (["t1", "0", "-1"], "invalid_length"),
        (["t9", "0", "4"], "unknown_track"),
    ] {
        assert_eq!(edit(&mut doc, "clip add", &args).unwrap_err().code(), code);
    }
    let wrong_id = Command::parse_text("clip remove", &["n1"]).unwrap_err();
    assert_eq!(wrong_id.code(), "invalid_argument");
    assert_eq!(
        wrong_id.message(),
        "invalid clip: expected an ID such as c1."
    );
}

#[test]
fn clip_remove_validates_every_id_then_removes_the_clips_and_notes_in_one_step() {
    let mut doc = track();
    edit(&mut doc, "track add", &[]).unwrap();
    edit(&mut doc, "clip add", &["t1", "0", "4"]).unwrap();
    edit(&mut doc, "clip add", &["t2", "8", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "1", "1"]).unwrap();
    edit(&mut doc, "note add", &["t2", "E4", "9", "1"]).unwrap();
    let before = doc.project().clone();
    let depth = doc.history_depths().0;
    let error = edit(&mut doc, "clip remove", &["c1", "c9"]).unwrap_err();
    assert_eq!(error.code(), "unknown_clip");
    assert_eq!(
        error.message(),
        "clip \"c9\" does not exist. Clips: c1 (t1, beats 0 to 4), c2 (t2, beats 8 to 12)."
    );
    assert_eq!(error.hint(), "Use ff clip list to find clip IDs.");
    let error = edit(&mut doc, "clip remove", &["c1", "c1"]).unwrap_err();
    assert_eq!(error.code(), "duplicate_clip");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (depth, 0));

    edit(&mut doc, "clip remove", &["c1", "c2"]).unwrap();
    for track in doc.project().tracks() {
        assert!(track.clips().is_empty());
        assert_eq!(track.note_count(), 0);
    }
    let error = edit(&mut doc, "clip remove", &["c1"]).unwrap_err();
    assert_eq!(error.message(), "clip \"c1\" does not exist. Clips: none.");
    assert_eq!(doc.history_depths(), (depth + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.project().tracks()[1].clips()[0].notes()[0].id(), "n2");
}

#[test]
fn batches_add_clips_with_notes_or_roll_back_at_the_overlapping_line() {
    let batch = || {
        [
            r#"{"cmd":"clip add","args":{"track":"t1","start":8,"length":4}}"#,
            r#"{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":9,"length":1}}"#,
        ]
        .into_iter()
        .map(|line| Command::parse_wire(serde_json::from_str(line).expect("valid fixture JSON")))
        .collect::<Result<Vec<_>, _>>()
    };
    let mut doc = track();
    let before = doc.project().clone();
    let depth = doc.history_depths().0;
    let mut overlapping = batch().unwrap();
    overlapping.push(Command::parse_text("clip add", &["t1", "10", "4"]).unwrap());
    let error = doc.execute_batch(overlapping).unwrap_err();
    assert_eq!(error.code(), "clip_overlap");
    assert!(error.message().starts_with("line 3 (clip add): "));
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (depth, 0));

    assert!(matches!(
        doc.execute_batch(batch().unwrap()).unwrap(),
        Outcome::Batch { applied: 2 }
    ));
    let [clip] = doc.project().tracks()[0].clips() else {
        panic!("expected one clip");
    };
    assert_eq!(clip.id(), "c1");
    assert_eq!(clip.notes()[0].id(), "n1");
    assert_eq!(doc.history_depths(), (depth + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}
