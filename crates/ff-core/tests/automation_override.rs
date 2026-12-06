//! Volume lane overrides and breakpoint moves are document edits.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Lane, Project};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test arguments"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("automation override"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "automation set", &["t1", "volume", "0", "0"]);
    edit(&mut doc, "automation set", &["t1", "volume", "32", "-60"]);
    doc
}

fn lane(doc: &Document) -> &Lane {
    &doc.project().tracks()[0].automation()[0]
}

fn one_undo_step(doc: &mut Document, name: &str, args: &[&str]) {
    let before = doc.project().clone();
    let (undo, _) = doc.history_depths();
    edit(doc, name, args);
    let after = doc.project().clone();
    assert_eq!(doc.history_depths(), (undo + 1, 0));
    doc.undo().expect("one undo");
    assert_eq!(doc.project(), &before);
    doc.redo().expect("one redo");
    assert_eq!(doc.project(), &after);
}

#[test]
fn enabling_and_disabling_preserves_breakpoints_through_undo_and_save() {
    let mut doc = song();
    let points = lane(&doc).points().to_vec();
    for (args, enabled) in [
        (&["t1", "volume", "off"][..], false),
        (&["t1", "volume", "on"][..], true),
        (&["t1", "volume"][..], false),
    ] {
        one_undo_step(&mut doc, "automation enable", args);
        assert_eq!(lane(&doc).enabled(), enabled);
        assert_eq!(lane(&doc).points(), points);
    }
    edit(&mut doc, "track volume", &["t1", "-12"]);
    assert!(!lane(&doc).enabled());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), *doc.project());
}

#[test]
fn enabling_a_missing_lane_leaves_the_document_unchanged() {
    let mut doc = song();
    edit(&mut doc, "track add", &["bass"]);
    let before = doc.project().clone();
    let history = doc.history_depths();
    let revision = doc.revision();
    let error = Command::parse_text("automation enable", &["t2", "volume", "on"])
        .and_then(|command| doc.execute(command))
        .unwrap_err();
    assert_eq!(error.code(), "no_lane");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), history);
    assert_eq!(doc.revision(), revision);
}
