//! Copy note selections through text and batch commands.
#![forbid(unsafe_code)]

use ff_core::{Clip, Command, CommandError, Document, Note, Outcome, Project, Ticks};
use serde_json::json;

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("fixture command parses")
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Outcome {
    doc.execute(command(name, args))
        .expect("fixture edit succeeds")
}

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("copy"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    for (pitch, start, length, velocity) in [
        ("G4", "1.25", "0.125", "80"),
        ("C4", "0", "0.25", "100"),
        ("E4", "0.5", "0.75", "50"),
    ] {
        edit(
            &mut doc,
            "note add",
            &["t1", pitch, start, length, "--vel", velocity],
        );
    }
    doc
}

fn clip<'a>(doc: &'a Document, id: &str) -> &'a Clip {
    doc.project().clip(id).expect("fixture clip exists").1
}

fn ids(notes: &[Note]) -> Vec<&str> {
    notes.iter().map(Note::id).collect()
}

fn rejected_copy(doc: &mut Document, args: &[&str]) -> CommandError {
    let before = doc.project().clone();
    let history = doc.history_depths();
    let revision = doc.revision();
    let error = doc
        .execute(command("note copy", args))
        .expect_err("copy must fail");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), history);
    assert_eq!(doc.revision(), revision);
    error
}

#[test]
fn places_the_first_note_at_the_requested_beat_and_keeps_the_phrase() {
    let mut doc = fixture();
    edit(&mut doc, "clip length", &["c1", "12"]);
    let sources = clip(&doc, "c1").notes().to_vec();
    let outcome = edit(&mut doc, "note copy", &["n3", "n1", "n2", "--to", "8"]);
    let notes = clip(&doc, "c1").notes();
    assert_eq!(&notes[..3], sources);
    assert_eq!(ids(&notes[3..]), ["n4", "n5", "n6"]);
    assert_eq!(json!(outcome), json!({"notes": ["n4", "n5", "n6"]}));
    for ((source, copy), start) in sources.iter().zip(&notes[3..]).zip([8.0, 8.5, 9.25]) {
        assert_eq!(copy.start(), Ticks::try_from(start).unwrap());
        assert_eq!(copy.pitch(), source.pitch());
        assert_eq!(copy.length(), source.length());
        assert_eq!(copy.vel(), source.vel());
    }
}

#[test]
fn copies_at_the_same_position_in_pitch_then_id_order() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "B4", "0", "1"]);
    edit(
        &mut doc,
        "note add",
        &["t1", "C4", "0", "0.5", "--vel", "90"],
    );
    let original = clip(&doc, "c1").notes().to_vec();
    let outcome = edit(&mut doc, "note copy", &["n5", "n4", "n2", "--to", "0"]);
    assert_eq!(json!(outcome), json!({"notes": ["n6", "n7", "n8"]}));
    let notes = clip(&doc, "c1").notes();
    assert_eq!(ids(notes), ["n2", "n5", "n6", "n7", "n4", "n8", "n3", "n1"]);
    for (source, index) in original.iter().zip([0, 1, 4, 6, 7]) {
        assert_eq!(&notes[index], source);
    }
    assert_eq!(notes[2].vel(), 100);
    assert_eq!(notes[3].vel(), 90);
    assert_eq!(notes[5].pitch(), notes[4].pitch());
}

#[test]
fn takes_an_explicit_note_clip_on_another_track_but_not_an_audio_clip() {
    let mut doc = fixture();
    let source = clip(&doc, "c1").clone();
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "clip add", &["t2", "8", "4"]);
    edit(
        &mut doc,
        "note copy",
        &["n2", "n1", "--to", "8", "--clip", "c2"],
    );
    assert_eq!(clip(&doc, "c1"), &source);
    let copies = clip(&doc, "c2").notes();
    assert_eq!(ids(copies), ["n4", "n5"]);
    assert_eq!(copies[0].start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(copies[1].start(), Ticks::try_from(9.25).unwrap());

    doc.execute(Command::AudioImport {
        file: "audio/kick.wav".into(),
        seconds: Some(0.5),
        source_stem: Some("kick".into()),
        track: None,
        start: None,
        length: Some(Ticks::BAR),
    })
    .unwrap();
    assert_eq!(
        rejected_copy(&mut doc, &["n2", "--to", "0", "--clip", "c3"]).code(),
        "audio_track"
    );
    assert_eq!(
        rejected_copy(&mut doc, &["n2", "--to", "0", "--clip", "c9"]).code(),
        "unknown_clip"
    );
}

#[test]
fn rejects_invalid_sources_and_requires_a_destination_beat() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C5", "8", "1"]);
    let error = rejected_copy(&mut doc, &["n2", "n4", "--to", "0"]);
    assert_eq!(error.code(), "invalid_argument");
    assert_eq!(error.message(), "notes are in different clips.");
    assert_eq!(error.hint(), "Copy from one clip at a time.");
    let error = rejected_copy(&mut doc, &["n2", "n2", "--to", "0"]);
    assert_eq!(error.code(), "invalid_argument");
    assert_eq!(error.message(), "duplicate note ID \"n2\".");
    assert_eq!(
        rejected_copy(&mut doc, &["n2", "n9", "--to", "0"]).code(),
        "unknown_note"
    );
    assert!(Command::parse_text("note copy", &["n1"]).is_err());
    assert!(Command::parse_text("note copy", &["--to", "0"]).is_err());
    assert_eq!(
        json!(edit(&mut doc, "note add", &["t1", "F4", "0", "1"])),
        json!({"note": "n5"})
    );
}

#[test]
fn only_admits_starts_in_the_first_pass_and_never_resizes_a_repeat() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "8", "4"]);
    edit(&mut doc, "clip loop", &["c2", "3"]);
    // This note can start in the first pass even when its end extends past it.
    edit(&mut doc, "note set", &["n3", "--length", "2"]);
    edit(
        &mut doc,
        "note copy",
        &["n2", "n3", "--to", "11", "--clip", "c2"],
    );
    let dest = clip(&doc, "c2");
    assert_eq!(dest.length(), Ticks::BAR);
    assert_eq!(dest.loops(), 3);
    assert_eq!(dest.notes()[1].start(), Ticks::try_from(11.5).unwrap());
    assert_eq!(dest.notes()[1].length(), Ticks::try_from(2.0).unwrap());

    for to in ["11.5", "7.5"] {
        let error = rejected_copy(&mut doc, &["n2", "n3", "--to", to, "--clip", "c2"]);
        assert_eq!(error.code(), "outside_clip");
        assert!(error.message().contains("clip c2"));
        assert!(error.message().contains("beats [8, 12)"));
        assert_eq!(error.hint(), "Paste inside the clip.");
    }
}

#[test]
fn grows_an_unrepeated_clip_like_note_add_without_crossing_the_next_clip() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "6", "4"]);
    for to in ["6", "6.25"] {
        let error = rejected_copy(&mut doc, &["n3", "--to", to]);
        assert_eq!(error.code(), "outside_clip");
        assert!(error.message().contains("clip c1"));
        assert!(error.message().contains("beats [0, 6)"));
    }
    edit(&mut doc, "note copy", &["n3", "--to", "5.5"]);
    assert_eq!(clip(&doc, "c1").length(), Ticks::try_from(6.0).unwrap());
    assert_eq!(ids(clip(&doc, "c1").notes()), ["n2", "n3", "n1", "n4"]);
    assert!(clip(&doc, "c2").notes().is_empty());
}

#[test]
fn rejects_starts_beyond_the_saveable_timeline() {
    let mut doc = fixture();
    let limit = (2.0_f64.powi(51) / 960.0).to_string();
    let error = rejected_copy(&mut doc, &["n2", "n1", "--to", &limit]);
    assert_eq!(error.code(), "invalid_start");
}

#[test]
fn undo_redo_and_clip_copy_keep_the_note_ids_distinct() {
    let mut doc = fixture();
    let before = doc.project().clone();
    let (undo, _) = doc.history_depths();
    let outcome = edit(&mut doc, "note copy", &["n2", "n3", "--to", "8"]);
    assert_eq!(json!(outcome), json!({"notes": ["n4", "n5"]}));
    let after = doc.project().clone();
    assert_eq!(clip(&doc, "c1").length(), Ticks::try_from(12.0).unwrap());
    assert_eq!(doc.history_depths(), (undo + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();
    assert_eq!(doc.project(), &after);

    edit(&mut doc, "clip copy", &["c1", "16"]);
    assert_eq!(
        ids(clip(&doc, "c2").notes()),
        ["n6", "n7", "n8", "n9", "n10"]
    );
    let outcome = edit(&mut doc, "note copy", &["n10", "--to", "26"]);
    assert_eq!(json!(outcome), json!({"notes": ["n11"]}));
}

#[test]
fn a_failing_batch_copy_does_not_leave_earlier_edits_or_consume_ids() {
    let mut doc = fixture();
    let before = doc.project().clone();
    let history = doc.history_depths();
    let wire_copy = |notes| {
        Command::parse_wire(json!({
            "cmd": "note copy", "args": {"note": notes, "to": 8}
        }))
        .expect("batch line parses")
    };
    let error = doc
        .execute_batch(vec![wire_copy(["n2", "n3"]), wire_copy(["n2", "n99"])])
        .unwrap_err();
    assert_eq!(error.code(), "unknown_note");
    assert_eq!(
        error.message(),
        "line 2 (note copy): note \"n99\" does not exist."
    );
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), history);
    assert_eq!(
        json!(edit(&mut doc, "note add", &["t1", "F4", "0", "1"])),
        json!({"note": "n4"})
    );
}
