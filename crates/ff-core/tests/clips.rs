//! Placement, editing and walking notes across clips.

use ff_core::{Command, CommandError, Cursor, Document, Outcome, Project, Ticks};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn track() -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &[]).expect("fixture can add a track");
    doc
}

fn add(doc: &mut Document, start: &str, length: &str) {
    edit(doc, "note add", &["t1", "C4", start, length]).expect("valid fixture note");
}

fn windows(doc: &Document) -> Vec<(&str, f64, f64)> {
    doc.project().tracks()[0]
        .clips()
        .iter()
        .map(|clip| (clip.id(), clip.start().beats(), clip.end().beats()))
        .collect()
}

#[test]
fn nearby_notes_extend_a_clip_and_distant_notes_make_another() {
    let mut doc = track();
    add(&mut doc, "17", "1");
    assert_eq!(windows(&doc), [("c1", 16.0, 20.0)]);
    add(&mut doc, "21", "1");
    assert_eq!(windows(&doc), [("c1", 16.0, 24.0)]);
    add(&mut doc, "40", "1");
    assert_eq!(windows(&doc), [("c1", 16.0, 24.0), ("c2", 40.0, 44.0)]);
}

#[test]
fn clip_growth_stops_at_the_next_clip_without_shortening_the_stored_note() {
    let mut doc = track();
    add(&mut doc, "0", "1");
    add(&mut doc, "2", "8");
    assert_eq!(windows(&doc), [("c1", 0.0, 12.0)]);

    let mut doc = track();
    add(&mut doc, "0", "1");
    add(&mut doc, "8", "1");
    add(&mut doc, "2", "8");
    assert_eq!(windows(&doc), [("c1", 0.0, 8.0), ("c2", 8.0, 12.0)]);
    assert_eq!(
        doc.project().tracks()[0].clips()[0].notes()[1].length(),
        "8".parse().unwrap()
    );
}

#[test]
fn a_new_clip_can_end_at_the_next_clips_start() {
    let mut doc = track();
    add(&mut doc, "16", "1");
    add(&mut doc, "15.5", "1");
    assert_eq!(windows(&doc), [("c2", 12.0, 16.0), ("c1", 16.0, 20.0)]);
}

#[test]
fn note_set_can_grow_but_cannot_leave_its_clip() {
    let mut doc = track();
    add(&mut doc, "17", "1");
    edit(&mut doc, "note set", &["n1", "--start", "40"]).unwrap();
    assert_eq!(windows(&doc), [("c1", 16.0, 44.0)]);
    assert_eq!(
        doc.project().tracks()[0].notes()[0].start(),
        "40".parse().unwrap()
    );

    let mut doc = track();
    add(&mut doc, "0", "1");
    add(&mut doc, "8", "1");
    add(&mut doc, "2", "8");
    add(&mut doc, "17", "1");
    let before = doc.project().clone();
    let revision = doc.revision();
    let error = edit(&mut doc, "note set", &["n3", "--start", "40"]).unwrap_err();
    assert_eq!(error.code(), "outside_clip");
    assert_eq!(
        error.message(),
        "note n3 cannot start at beat 40: its clip c1 covers beats 0 to 8."
    );
    assert_eq!(error.hint(), "Keep the start inside the clip.");
    let error = edit(&mut doc, "note set", &["n4", "--start", "0"]).unwrap_err();
    assert_eq!(error.code(), "outside_clip");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision);
}

#[test]
fn walk_and_seek_skip_empty_clips_and_cut_notes_at_clip_ends() {
    let mut doc = track();
    add(&mut doc, "0", "1");
    add(&mut doc, "8", "1");
    add(&mut doc, "16", "1");
    add(&mut doc, "2", "8");
    edit(&mut doc, "note remove", &["n1"]).unwrap();
    edit(&mut doc, "note clear", &["t1", "--from", "8", "--to", "12"]).unwrap();
    let track = &doc.project().tracks()[0];
    assert_eq!(track.clips().len(), 3);
    let walk = |mut cursor| {
        let mut notes = Vec::new();
        while let Some(sounding) = track.sounding(cursor) {
            assert_eq!(sounding.pass, 0);
            notes.push((
                sounding.note.id(),
                sounding.start.beats(),
                sounding.end.beats(),
            ));
            cursor = track.after(cursor);
        }
        notes
    };
    let all = walk(Cursor::default());
    assert_eq!(all, [("n4", 2.0, 8.0), ("n3", 16.0, 17.0)]);
    let beat: Ticks = "8".parse().unwrap();
    assert_eq!(walk(track.seek(|start| start < beat)), all[1..]);
    assert_eq!(track.sounding_note("n4", 0).unwrap().end, beat);
    assert!(track.sounding_note("n4", 1).is_none());
}

#[test]
fn undo_and_redo_restore_clip_creation_with_the_same_ids() {
    let mut doc = track();
    add(&mut doc, "17", "1");
    let added = doc.project().clone();
    doc.undo().unwrap();
    assert!(doc.project().tracks()[0].clips().is_empty());
    doc.redo().unwrap();
    assert_eq!(doc.project(), &added);
    assert_eq!(windows(&doc), [("c1", 16.0, 20.0)]);
    assert_eq!(doc.project().tracks()[0].notes()[0].id(), "n1");
}
