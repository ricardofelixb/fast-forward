//! Arrange clips through the command registry and document history.
#![forbid(unsafe_code)]

use ff_core::{Command, CommandError, Document, Outcome, Project, Ticks};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn phrase() -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &["lead"]).expect("add lead track");
    edit(&mut doc, "track add", &["bass"]).expect("add bass track");
    edit(&mut doc, "clip add", &["t1", "0", "4"]).expect("add clip");
    edit(&mut doc, "note add", &["t1", "C4", "1", "1", "--vel", "83"]).expect("add note");
    doc
}

fn beat(value: f64) -> Ticks {
    Ticks::try_from(value).expect("fixture beat is representable")
}

#[test]
fn moves_a_clip_with_its_notes_in_one_undo_step() {
    let mut doc = phrase();
    let before = doc.project().clone();
    edit(&mut doc, "clip move", &["c1", "8"]).unwrap();
    let (track, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(track.id(), "t1");
    assert_eq!((clip.start(), clip.end()), (beat(8.0), beat(12.0)));
    assert_eq!(clip.notes()[0].id(), "n1");
    assert_eq!(clip.notes()[0].start(), beat(9.0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn moves_a_clip_to_another_track_with_the_same_note_id() {
    let mut doc = phrase();
    let before = doc.project().clone();
    edit(&mut doc, "clip move", &["c1", "8", "--track", "t2"]).unwrap();
    assert_eq!(doc.project().track("t1").unwrap().clips(), []);
    let (track, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(clip.start(), beat(8.0));
    let notes: Vec<_> = doc.project().notes_in("t2", None, None).unwrap().collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].id(), "n1");
    assert_eq!(notes[0].start(), beat(9.0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn moving_ignores_the_source_but_rejects_any_other_overlap() {
    let mut doc = phrase();
    edit(&mut doc, "clip add", &["t1", "6", "4"]).unwrap();
    edit(&mut doc, "clip move", &["c1", "2"]).unwrap();
    assert_eq!(doc.project().clip("c1").unwrap().1.start(), beat(2.0));
    let before = doc.project().clone();
    let revision = doc.revision();
    let error = edit(&mut doc, "clip move", &["c1", "3"]).unwrap_err();
    assert_eq!(error.code(), "clip_overlap");
    assert_eq!(
        error.message(),
        "clip c1 would overlap c2 (beats 6 to 10) on t1."
    );
    for (args, code) in [
        (&["c1", "-4"][..], "invalid_start"),
        (&["c1", "2345624805922.1333"][..], "invalid_start"),
        (&["c9", "8"][..], "unknown_clip"),
        (&["c1", "8", "--track", "t9"][..], "unknown_track"),
    ] {
        assert_eq!(edit(&mut doc, "clip move", args).unwrap_err().code(), code);
    }
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision);

    edit(&mut doc, "clip move", &["c1", "10"]).unwrap();
    let clips = doc.project().track("t1").unwrap().clips();
    assert_eq!(
        clips.iter().map(ff_core::Clip::id).collect::<Vec<_>>(),
        ["c2", "c1"]
    );
    edit(&mut doc, "clip move", &["c1", "0", "--track", "t1"]).unwrap();
    let clips = doc.project().track("t1").unwrap().clips();
    assert_eq!(
        clips.iter().map(ff_core::Clip::id).collect::<Vec<_>>(),
        ["c1", "c2"]
    );
}

#[test]
fn moving_by_a_third_of_a_beat_and_back_preserves_the_ticks() {
    let mut doc = phrase();
    edit(
        &mut doc,
        "note set",
        &["n1", "--start", "0.3333333333333333"],
    )
    .unwrap();
    let before = doc.project().clone();
    edit(&mut doc, "clip move", &["c1", "0.3333333333333333"]).unwrap();
    let (_, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(clip.notes()[0].start(), beat(2.0 / 3.0));
    edit(&mut doc, "clip move", &["c1", "0"]).unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn copies_a_phrase_with_independent_notes_and_undo() {
    let mut doc = phrase();
    let before = doc.project().clone();
    let Outcome::Clip { clip } = edit(&mut doc, "clip copy", &["c1", "4"]).unwrap() else {
        panic!("expected the new clip ID");
    };
    assert_eq!(clip, "c2");
    let (track, clip) = doc.project().clip("c2").unwrap();
    assert_eq!(track.id(), "t1");
    assert_eq!((clip.start(), clip.end()), (beat(4.0), beat(8.0)));
    let [copy] = clip.notes() else {
        panic!("expected one copied note")
    };
    let source = &before.clip("c1").unwrap().1.notes()[0];
    assert_eq!(copy.id(), "n2");
    assert_eq!(copy.start(), beat(5.0));
    assert_eq!(copy.pitch(), source.pitch());
    assert_eq!(copy.length(), source.length());
    assert_eq!(copy.vel(), source.vel());
    edit(&mut doc, "note set", &["n2", "--pitch", "D4"]).unwrap();
    assert_eq!(&doc.project().clip("c1").unwrap().1.notes()[0], source);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn copy_allocates_ids_in_source_note_order_only_on_success() {
    let mut doc = phrase();
    edit(&mut doc, "note add", &["t1", "F4", "3", "1"]).unwrap();
    edit(&mut doc, "note add", &["t1", "A4", "0", "1"]).unwrap();
    let before = doc.project().clone();
    for (args, code) in [
        (&["c1", "1"][..], "clip_overlap"),
        (&["c1", "-1"][..], "invalid_start"),
        (&["c9", "4"][..], "unknown_clip"),
        (&["c1", "4", "--track", "t9"][..], "unknown_track"),
    ] {
        assert_eq!(edit(&mut doc, "clip copy", args).unwrap_err().code(), code);
    }
    assert_eq!(doc.project(), &before);
    edit(&mut doc, "clip copy", &["c1", "0", "--track", "t2"]).unwrap();
    let (track, copy) = doc.project().clip("c2").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(
        doc.project().clip("c1").unwrap().1,
        before.clip("c1").unwrap().1
    );
    assert_eq!(
        copy.notes()
            .iter()
            .map(ff_core::Note::id)
            .collect::<Vec<_>>(),
        ["n4", "n5", "n6"]
    );
    assert_eq!(
        copy.notes()
            .iter()
            .map(ff_core::Note::start)
            .collect::<Vec<_>>(),
        [beat(0.0), beat(1.0), beat(3.0)]
    );
    assert_eq!(doc.project().next_note_number(), 7);
    assert_eq!(
        serde_json::to_value(doc.project()).unwrap()["next_id"]["clip"],
        3
    );
}

#[test]
fn a_copy_overlap_names_the_source_and_the_blocking_clip() {
    let mut doc = phrase();
    edit(&mut doc, "clip length", &["c1", "8"]).unwrap();
    edit(&mut doc, "clip add", &["t2", "0", "4"]).unwrap();
    let error = edit(&mut doc, "clip copy", &["c2", "4", "--track", "t1"]).unwrap_err();
    assert_eq!(error.code(), "clip_overlap");
    assert_eq!(
        error.message(),
        "copy of c2 would overlap c1 (beats 0 to 8) on t1."
    );
}

#[test]
fn resizes_without_leaving_notes_outside_or_overlapping_other_clips() {
    let mut doc = phrase();
    edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    edit(&mut doc, "clip length", &["c1", "8"]).unwrap();
    let clip = doc.project().clip("c1").unwrap().1;
    assert_eq!((clip.start(), clip.end()), (beat(0.0), beat(8.0)));
    let before = doc.project().clone();
    let error = edit(&mut doc, "clip length", &["c1", "1"]).unwrap_err();
    assert_eq!(error.code(), "clip_too_short");
    assert!(error.message().contains("note n1 starts at beat 1"));
    for (args, code) in [
        (&["c1", "12"][..], "clip_overlap"),
        (&["c1", "0"][..], "invalid_length"),
        (&["c9", "4"][..], "unknown_clip"),
    ] {
        assert_eq!(
            edit(&mut doc, "clip length", args).unwrap_err().code(),
            code
        );
    }
    assert_eq!(doc.project(), &before);

    edit(&mut doc, "note add", &["t1", "D4", "2", "1"]).unwrap();
    edit(&mut doc, "note add", &["t1", "E4", "3", "1"]).unwrap();
    let error = edit(&mut doc, "clip length", &["c1", "2"]).unwrap_err();
    assert_eq!(
        error.message(),
        "clip c1 cannot end at beat 2: note n3 starts at beat 3."
    );
    assert_eq!(
        error.hint(),
        "Move or remove the notes from beat 2 on first, e.g. fast-forward note clear t1 --from 2."
    );
}

#[test]
fn shortening_cuts_playback_without_truncating_the_stored_note() {
    let mut doc = phrase();
    edit(&mut doc, "clip length", &["c1", "8"]).unwrap();
    edit(&mut doc, "note set", &["n1", "--length", "6"]).unwrap();
    let before = doc.project().clone();
    edit(&mut doc, "clip length", &["c1", "4"]).unwrap();
    let (track, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(clip.notes(), before.clip("c1").unwrap().1.notes());
    assert_eq!(track.sounding_note("n1", 0).unwrap().end, beat(4.0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}
