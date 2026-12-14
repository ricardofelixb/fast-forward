//! Clip loops share one stored phrase across playback passes.
#![forbid(unsafe_code)]

use ff_core::{Command, CommandError, Cursor, Document, Outcome, Project, Ticks};

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn phrase() -> Document {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &["drums"]).expect("add track");
    edit(&mut doc, "clip add", &["t1", "0", "4"]).expect("add clip");
    doc
}

fn beat(value: f64) -> Ticks {
    Ticks::try_from(value).expect("fixture beat is representable")
}

#[test]
fn split_divides_crossing_notes_and_keeps_each_loops_playback() {
    for (span, cut, muted, expected) in [
        ("4", "2", false, &[(1.0, 2.0), (2.0, 3.0), (3.5, 4.0)][..]),
        (
            "10",
            "6",
            true,
            &[
                (1.0, 3.0),
                (3.5, 4.0),
                (5.0, 6.0),
                (6.0, 7.0),
                (7.5, 8.0),
                (9.0, 10.0),
            ][..],
        ),
    ] {
        let mut doc = phrase();
        edit(&mut doc, "clip loop", &["c1", "2"]).unwrap();
        edit(&mut doc, "note add", &["t1", "C4", "1", "2"]).unwrap();
        edit(&mut doc, "note add", &["t1", "E4", "3.5", "1"]).unwrap();
        edit(&mut doc, "clip span", &["c1", span]).unwrap();
        if muted {
            edit(&mut doc, "clip mute", &["c1", "on"]).unwrap();
        }
        let before = doc.project().clone();
        for edge in ["0", span] {
            assert_eq!(
                edit(&mut doc, "clip split", &["c1", edge])
                    .unwrap_err()
                    .code(),
                "invalid_split"
            );
        }
        assert_eq!(
            serde_json::to_value(edit(&mut doc, "clip split", &["c1", cut]).unwrap()).unwrap(),
            serde_json::json!({"left":"c1","right":"c2"})
        );
        let track = doc.project().track("t1").unwrap();
        assert_eq!(track.clips()[0].end(), track.clips()[1].start());
        assert!(track.clips().iter().all(|clip| clip.muted() == muted));
        if muted {
            assert!(track.sounding(Cursor::default()).is_none());
        }
        let mut playback = Document::new(doc.project().clone());
        if muted {
            for id in ["c1", "c2"] {
                edit(&mut playback, "clip mute", &[id, "off"]).unwrap();
            }
        }
        let track = playback.project().track("t1").unwrap();
        let mut cursor = Cursor::default();
        let mut ids = std::collections::BTreeSet::new();
        for &(start, end) in expected {
            let note = track.sounding(cursor).unwrap();
            assert_eq!((note.start, note.end), (beat(start), beat(end)));
            assert!(ids.insert(note.note.id()));
            cursor = track.after(cursor);
        }
        assert!(track.sounding(cursor).is_none());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.ffp");
        doc.project().save(&path).unwrap();
        assert_eq!(&Project::load(&path).unwrap(), doc.project());
        doc.undo().unwrap();
        assert_eq!(&before, doc.project());
    }
}

#[test]
fn count_changes_the_span_in_one_undo_step() {
    let mut doc = phrase();
    edit(&mut doc, "clip loop", &["c1", "4"]).unwrap();
    let clip = doc.project().clip("c1").unwrap().1;
    assert_eq!(clip.loops(), 4);
    assert_eq!(clip.end(), beat(16.0));
    doc.undo().unwrap();
    assert_eq!(doc.project().clip("c1").unwrap().1.end(), beat(4.0));

    for count in ["0", "1001", "1.5"] {
        let error = Command::parse_text("clip loop", &["c1", count]).unwrap_err();
        assert!(error.message().contains("1 to 1000"), "{error}");
    }
    assert_eq!(
        edit(&mut doc, "clip loop", &["c2", "4"])
            .unwrap_err()
            .code(),
        "unknown_clip"
    );
}

#[test]
fn arrangement_checks_the_full_span_but_keeps_the_first_pass_window() {
    let mut doc = phrase();
    edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    assert_eq!(
        edit(&mut doc, "clip loop", &["c1", "3"])
            .unwrap_err()
            .code(),
        "clip_overlap"
    );
    edit(&mut doc, "clip loop", &["c1", "2"]).unwrap();
    for (name, args) in [
        ("clip add", &["t1", "4", "1"][..]),
        ("clip length", &["c1", "5"][..]),
        ("clip move", &["c1", "4"][..]),
    ] {
        assert_eq!(
            edit(&mut doc, name, args).unwrap_err().code(),
            "clip_overlap"
        );
    }
    edit(&mut doc, "clip add", &["t1", "16", "4"]).unwrap();
    assert_eq!(
        edit(&mut doc, "clip copy", &["c1", "12"])
            .unwrap_err()
            .code(),
        "clip_overlap"
    );
    edit(&mut doc, "clip copy", &["c1", "20"]).unwrap();
    let copy = doc.project().clip("c4").unwrap().1;
    assert_eq!((copy.loops(), copy.end()), (2, beat(28.0)));
}

#[test]
fn the_walk_repeats_and_cuts_notes_in_every_pass() {
    let mut doc = phrase();
    edit(&mut doc, "clip loop", &["c1", "3"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "1", "1"]).unwrap();
    edit(&mut doc, "note add", &["t1", "E4", "3.5", "1"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "12", "4"]).unwrap();
    edit(&mut doc, "clip loop", &["c2", "1000"]).unwrap();
    let track = doc.project().track("t1").unwrap();
    let mut cursor = Cursor::default();
    for (pass, start, end) in [
        (0, 1.0, 2.0),
        (0, 3.5, 4.0),
        (1, 5.0, 6.0),
        (1, 7.5, 8.0),
        (2, 9.0, 10.0),
        (2, 11.5, 12.0),
    ] {
        let note = track.sounding(cursor).unwrap();
        assert_eq!(
            (note.pass, note.start, note.end),
            (pass, beat(start), beat(end))
        );
        cursor = track.after(cursor);
    }
    assert!(track.sounding(cursor).is_none());
    for (boundary, first) in [(0.0, 1.0), (3.6, 5.0), (7.0, 7.5), (8.0, 9.0)] {
        let cursor = track.seek(|start| start < beat(boundary));
        assert_eq!(track.sounding(cursor).unwrap().start, beat(first));
    }
    assert!(
        track
            .sounding(track.seek(|start| start < beat(12.0)))
            .is_none()
    );
    assert_eq!(track.sounding_note("n1", 2).unwrap().start, beat(9.0));
    assert!(track.sounding_note("n1", 3).is_none());
}

#[test]
fn muted_clips_keep_their_notes_but_do_not_play_any_pass() {
    let mut doc = phrase();
    edit(&mut doc, "clip loop", &["c1", "2"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "1", "1"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "E4", "8", "1"]).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    let old: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(old["tracks"][0]["clips"][0].get("muted").is_none());
    let mut doc = Document::new(Project::load(&path).unwrap());
    let current = |doc: &Document| {
        let track = doc.project().track("t1").expect("fixture track exists");
        track.sounding(Cursor::default()).map(|note| note.start)
    };
    assert_eq!(current(&doc), Some(beat(1.0)));

    edit(&mut doc, "clip mute", &["c1", "on"]).unwrap();
    assert_eq!(current(&doc), Some(beat(8.0)));
    let track = doc.project().track("t1").unwrap();
    assert_eq!(
        track
            .sounding(track.seek(|start| start < beat(2.0)))
            .unwrap()
            .start,
        beat(8.0)
    );
    assert_eq!(track.sounding_note("n1", 1).unwrap().start, beat(5.0));
    edit(&mut doc, "note set", &["n1", "--start", "2"]).unwrap();
    doc.project().save(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["clips"][0]["muted"], true);
    let mut reopened = Document::new(Project::load(&path).unwrap());
    assert_eq!(current(&reopened), Some(beat(8.0)));
    edit(&mut reopened, "clip mute", &["c1"]).unwrap();
    assert_eq!(current(&reopened), Some(beat(2.0)));
    reopened.undo().unwrap();
    assert_eq!(current(&reopened), Some(beat(8.0)));
    edit(&mut reopened, "clip mute", &["c1", "off"]).unwrap();
    assert_eq!(current(&reopened), Some(beat(2.0)));
}

#[test]
fn a_partial_last_pass_plays_only_the_notes_that_fit() {
    let mut doc = phrase();
    edit(&mut doc, "note add", &["t1", "C4", "1", "2"]).unwrap();
    edit(&mut doc, "note add", &["t1", "E4", "3", "1"]).unwrap();
    edit(&mut doc, "clip span", &["c1", "10"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "10", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "G4", "10", "1"]).unwrap();

    let track = doc.project().track("t1").unwrap();
    let mut cursor = Cursor::default();
    for (pass, start, end) in [
        (0, 1.0, 3.0),
        (0, 3.0, 4.0),
        (1, 5.0, 7.0),
        (1, 7.0, 8.0),
        (2, 9.0, 10.0),
        (0, 10.0, 11.0),
    ] {
        let note = track.sounding(cursor).unwrap();
        assert_eq!(
            (note.pass, note.start, note.end),
            (pass, beat(start), beat(end))
        );
        cursor = track.after(cursor);
    }
    assert!(track.sounding(cursor).is_none());
    let cursor = track.seek(|start| start < beat(9.5));
    assert_eq!(track.sounding(cursor).unwrap().note.id(), "n3");
    assert!(track.sounding_note("n2", 2).is_none());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    let reopened = Project::load(&path).unwrap();
    assert_eq!(
        reopened.clip("c1").unwrap().1,
        doc.project().clip("c1").unwrap().1
    );
}

#[test]
fn hidden_notes_stay_in_song_order_after_trimming() {
    let mut doc = phrase();
    edit(&mut doc, "note add", &["t1", "C4", "3", "1"]).unwrap();
    edit(&mut doc, "clip span", &["c1", "2"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "2", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "E4", "2", "1"]).unwrap();
    let project = doc.project();
    let starts =
        |notes: Vec<&ff_core::Note>| notes.iter().map(|note| note.start()).collect::<Vec<_>>();
    let expected = [beat(2.0), beat(3.0)];
    assert_eq!(starts(project.track("t1").unwrap().notes()), expected);
    assert_eq!(
        starts(project.notes_in("t1", None, None).unwrap().collect()),
        expected
    );
}

#[test]
fn note_edits_fold_repeats_into_the_window_without_growing_it() {
    let mut doc = phrase();
    edit(&mut doc, "clip loop", &["c1", "3"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "9", "1"]).unwrap();
    let track = doc.project().track("t1").unwrap();
    assert_eq!(track.clips().len(), 1);
    assert_eq!(track.notes()[0].start(), beat(1.0));
    assert_eq!(
        doc.project()
            .notes_in("t1", Some(beat(8.0)), Some(beat(12.0)))
            .unwrap()
            .count(),
        0
    );
    edit(&mut doc, "note add", &["t1", "E4", "3", "4"]).unwrap();
    edit(&mut doc, "note set", &["n1", "--length", "8"]).unwrap();
    assert_eq!(
        edit(&mut doc, "note set", &["n1", "--start", "4"])
            .unwrap_err()
            .code(),
        "outside_clip"
    );
    assert_eq!(doc.project().clip("c1").unwrap().1.length(), beat(4.0));
    edit(&mut doc, "note add", &["t1", "G4", "13", "1"]).unwrap();
    let clip = doc.project().clip("c2").unwrap().1;
    assert_eq!((clip.start(), clip.end()), (beat(12.0), beat(16.0)));
}

#[test]
fn loading_converts_legacy_loop_counts_and_checks_spans_and_windows() {
    let mut doc = phrase();
    edit(&mut doc, "note add", &["t1", "C4", "1", "1"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "8", "4"]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let clips = &mut file["tracks"][0]["clips"];
    for clip in clips.as_array().unwrap() {
        assert_eq!(clip["span_ticks"], 3840);
        assert!(clip.get("loops").is_none());
        assert_eq!(clip.get("audio"), Some(&serde_json::Value::Null));
    }
    clips[0].as_object_mut().unwrap().remove("span_ticks");
    let write = |file: &serde_json::Value| {
        std::fs::write(&path, serde_json::to_vec(file).expect("encode fixture"))
            .expect("write fixture");
    };
    write(&file);
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("clip must have either span_ticks or a legacy loop count")
    );
    for count in [0, -1, 1001] {
        file["tracks"][0]["clips"][0]["loops"] = count.into();
        write(&file);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.contains("clip has an invalid start, length, span, or loop count"),
            "{error}"
        );
    }
    file["tracks"][0]["clips"][0]["loops"] = 3.into();
    write(&file);
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("clips overlap")
    );
    file["tracks"][0]["clips"][0]["loops"] = 2.into();
    write(&file);
    let loaded = Project::load(&path).unwrap();
    let clip = loaded.clip("c1").unwrap().1;
    assert_eq!((clip.length(), clip.span()), (beat(4.0), beat(8.0)));
    loaded.save(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["clips"][0]["span_ticks"], 7680);
    assert!(saved["tracks"][0]["clips"][0].get("loops").is_none());

    file["tracks"][0]["clips"][0]["notes"][0]["start"] = 5.into();
    write(&file);
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("note starts outside its clip")
    );
}
