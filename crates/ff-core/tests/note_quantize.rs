//! Quantize note starts through the command interface.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Note, Outcome, Project, Ticks};
use serde_json::json;

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("fixture command parses")
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Outcome {
    doc.execute(command(name, args))
        .expect("fixture edit succeeds")
}

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("quantize"));
    edit(&mut doc, "track add", &["lead"]);
    doc
}

fn notes<'a>(doc: &'a Document, track: &str) -> Vec<&'a Note> {
    doc.project()
        .notes_in(track, None, None)
        .expect("fixture track exists")
        .collect()
}

fn ticks(count: i32) -> Ticks {
    Ticks::try_from(f64::from(count) / 960.0).expect("fixture time fits")
}

#[test]
fn snaps_to_the_nearest_grid_line_and_keeps_note_properties() {
    let mut doc = fixture();
    for (pitch, start, velocity) in [
        ("G4", "0.1", "90"),
        ("E4", "0.13", "80"),
        ("C4", "0.37", "70"),
        ("A4", "0.9", "60"),
        ("B4", "1.125", "50"),
    ] {
        edit(
            &mut doc,
            "note add",
            &["t1", pitch, start, "0.5", "--vel", velocity],
        );
    }
    let before = doc.project().clone();
    let original = before
        .notes_in("t1", None, None)
        .unwrap()
        .collect::<Vec<_>>();

    let outcome = edit(
        &mut doc,
        "note quantize",
        &["n1", "n2", "n3", "n4", "n5", "--grid", "0.25"],
    );
    assert!(matches!(
        outcome,
        Outcome::Changed {
            command: "note quantize"
        }
    ));
    let quantized = notes(&doc, "t1");
    for (note, (index, start)) in
        quantized
            .iter()
            .zip([(0, 0), (2, 240), (1, 240), (3, 960), (4, 1200)])
    {
        let original = original[index];
        assert_eq!(note.id(), original.id());
        assert_eq!(note.pitch(), original.pitch());
        assert_eq!(note.length(), original.length());
        assert_eq!(note.vel(), original.vel());
        assert_eq!(note.start(), ticks(start));
    }
    assert_eq!(quantized.len(), original.len());
}

#[test]
fn scales_the_move_and_rounds_half_ticks_away_from_zero() {
    let mut doc = fixture();
    for start in ["0.1", "0.001", "0.249", "0.3"] {
        edit(&mut doc, "note add", &["t1", "C4", start, "0.5"]);
    }
    edit(
        &mut doc,
        "note quantize",
        &["n1", "n2", "n3", "--grid", "0.25", "--amount", "50"],
    );
    edit(&mut doc, "note quantize", &["n4", "--grid", "0.333333"]);
    assert_eq!(
        notes(&doc, "t1")
            .iter()
            .map(|n| n.start())
            .collect::<Vec<_>>(),
        [0, 48, 240, 320].map(ticks)
    );
    let before = doc.project().clone();
    let revision = doc.revision();
    let (undo, _) = doc.history_depths();
    edit(
        &mut doc,
        "note quantize",
        &["n1", "--grid", "1", "--amount", "0"],
    );
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision + 1);
    assert_eq!(doc.history_depths(), (undo + 1, 0));
}

#[test]
fn rounds_half_ticks_away_from_zero_for_fractional_percentages() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C4", "1.5625", "0.5"]);
    edit(
        &mut doc,
        "note quantize",
        &["n1", "--grid", "4", "--amount", "0.7"],
    );
    // 0.7 percent of 1500 ticks is 10.5 ticks toward zero.
    assert_eq!(notes(&doc, "t1")[0].start(), ticks(1489));
}

#[test]
fn quantizes_only_inside_the_first_pass_of_a_repeated_clip() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    edit(&mut doc, "clip loop", &["c1", "3"]);
    edit(&mut doc, "note add", &["t1", "C4", "3.95", "0.5"]);
    edit(&mut doc, "note quantize", &["n1", "--grid", "0.25"]);
    let (_, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(clip.notes()[0].start(), ticks(3600));
    assert_eq!(
        (clip.start(), clip.length(), clip.loops()),
        (ticks(0), ticks(3840), 3)
    );
}

#[test]
fn grows_an_unrepeated_clip_without_crossing_the_next_clip() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "4", "4"]);
    edit(&mut doc, "clip add", &["t1", "8", "4"]);
    edit(&mut doc, "note add", &["t1", "C4", "7", "1"]);
    edit(&mut doc, "note add", &["t1", "C4", "11", "1"]);
    let mut expected = Document::new(doc.project().clone());
    edit(&mut expected, "note set", &["n1", "--start", "4"]);
    edit(&mut expected, "note set", &["n2", "--start", "12"]);

    edit(&mut doc, "note quantize", &["n1", "n2", "--grid", "4"]);
    assert_eq!(
        notes(&doc, "t1")
            .iter()
            .map(|n| n.start())
            .collect::<Vec<_>>(),
        [3840, 11520].map(ticks)
    );
    assert_eq!(doc.project().clip("c2").unwrap().1.length(), ticks(7680));
    assert_eq!(doc.project(), expected.project());
}

#[test]
fn grows_a_clip_to_fit_an_already_aligned_note() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    edit(&mut doc, "clip add", &["t1", "4", "4"]);
    edit(&mut doc, "note add", &["t1", "C4", "3", "3"]);
    edit(&mut doc, "clip remove", &["c2"]);
    assert_eq!(doc.project().clip("c1").unwrap().1.length(), ticks(3840));

    let mut expected = Document::new(doc.project().clone());
    edit(&mut expected, "note set", &["n1", "--start", "3"]);
    assert_eq!(
        expected.project().clip("c1").unwrap().1.length(),
        ticks(7680)
    );

    edit(&mut doc, "note quantize", &["n1", "--grid", "1"]);
    assert_eq!(doc.project().clip("c1").unwrap().1.length(), ticks(7680));
    assert_eq!(doc.project(), expected.project());
}

#[test]
fn grows_a_clip_to_fit_a_note_when_no_grid_line_fits() {
    let mut doc = fixture();
    for start in ["1", "2", "3"] {
        edit(&mut doc, "clip add", &["t1", start, "1"]);
    }
    edit(&mut doc, "note add", &["t1", "C4", "1.5", "2"]);
    edit(&mut doc, "clip remove", &["c2"]);
    assert_eq!(doc.project().clip("c1").unwrap().1.length(), ticks(960));

    let mut expected = Document::new(doc.project().clone());
    edit(&mut expected, "note set", &["n1", "--start", "1.5"]);
    edit(&mut doc, "note quantize", &["n1", "--grid", "4"]);

    let (_, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(clip.notes()[0].start(), ticks(1440));
    assert_eq!(clip.length(), ticks(1920));
    assert_eq!(doc.project(), expected.project());
}

#[test]
fn leaves_a_note_in_place_when_its_repeated_clip_contains_no_grid_line() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "1", "2"]);
    edit(&mut doc, "clip loop", &["c1", "2"]);
    edit(&mut doc, "note add", &["t1", "C4", "2.5", "0.5"]);
    let before = doc.project().clone();
    edit(&mut doc, "note quantize", &["n1", "--grid", "4"]);
    assert_eq!(doc.project(), &before);
}

#[test]
fn quantizes_notes_across_tracks_in_one_undo_step() {
    let mut doc = fixture();
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "note add", &["t1", "C4", "0.1", "1"]);
    edit(&mut doc, "clip add", &["t2", "1.1", "1"]);
    edit(&mut doc, "note add", &["t2", "C3", "1.12", "0.5"]);
    let before = doc.project().clone();
    let (undo, _) = doc.history_depths();
    edit(&mut doc, "note quantize", &["n2", "n1", "--grid", "0.25"]);
    assert_eq!(notes(&doc, "t1")[0].start(), ticks(0));
    assert_eq!(notes(&doc, "t2")[0].start(), ticks(1200));
    assert_eq!(doc.history_depths(), (undo + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn keeps_tick_precision_and_rejects_starts_that_cannot_be_saved() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C4", "0.1", "0.5"]);
    let time = |ticks: i64| Ticks::try_from(ticks as f64 / 960.0).unwrap();
    let limit = 1_i64 << 51;
    let place = |start| Command::NoteSet {
        note: "n1".into(),
        pitch: None,
        start: Some(time(start)),
        length: None,
        vel: None,
    };
    let snap = |grid, amount| Command::NoteQuantize {
        note: vec!["n1".into()],
        grid: time(grid),
        amount,
    };
    let start = 1_125_899_906_841_624;
    doc.execute(place(start)).unwrap();
    doc.execute(snap(limit, 27.0)).unwrap();
    // The exact move is 303992974847238.48 ticks, just short of a half tick.
    assert_eq!(
        notes(&doc, "t1")[0].start(),
        time(start - 303_992_974_847_238)
    );

    doc.execute(place(limit - 1)).unwrap();
    let before = doc.project().clone();
    let revision = doc.revision();
    let error = doc.execute(snap(limit / 2 + 1, 100.0)).unwrap_err();
    assert_eq!(error.code(), "invalid_start");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision);
}

#[test]
fn invalid_quantize_requests_leave_the_project_and_history_untouched() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C4", "0.1", "0.5"]);
    let before = doc.project().clone();
    let revision = doc.revision();
    let history = doc.history_depths();
    for (ids, grid, amount, code) in [
        (&["n1", "n9"][..], 0.25, 100.0, "unknown_note"),
        (&["n1", "n1"][..], 0.25, 100.0, "invalid_argument"),
        (&["n1"][..], 0.0, 100.0, "invalid_argument"),
        (&["n1"][..], 0.25, 101.0, "invalid_argument"),
    ] {
        let error = doc
            .execute(Command::NoteQuantize {
                note: ids.iter().map(ToString::to_string).collect(),
                grid: Ticks::try_from(grid).unwrap(),
                amount,
            })
            .unwrap_err();
        assert_eq!(error.code(), code);
        if ids == ["n1", "n1"] {
            assert_eq!(error.message(), "duplicate note ID \"n1\".");
        }
        assert_eq!(doc.project(), &before);
        assert_eq!(doc.revision(), revision);
        assert_eq!(doc.history_depths(), history);
    }
    for args in [
        json!({"note": ["n1"], "grid": 0.0005}),
        json!({"note": ["n1"], "grid": 0.25, "amount": 101}),
        json!({"note": ["n1"]}),
        json!({"note": [], "grid": 0.25}),
    ] {
        let error = Command::parse_wire(json!({"cmd": "note quantize", "args": args})).unwrap_err();
        assert_eq!(error.code(), "invalid_argument");
    }
    let quantize = Command::parse_wire(json!({
        "cmd": "note quantize", "args": {"note": ["n1", "n9"], "grid": 0.25}
    }))
    .unwrap();
    let error = doc
        .execute_batch(vec![command("tempo set", &["90"]), quantize])
        .unwrap_err();
    assert_eq!(error.code(), "unknown_note");
    assert_eq!(
        error.message(),
        "line 2 (note quantize): note \"n9\" does not exist."
    );
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.history_depths(), history);
}
