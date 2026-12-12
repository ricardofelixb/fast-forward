//! Swing note starts through the command interface.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Note, Outcome, Project, Ticks};
use serde_json::json;

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Outcome {
    let command = Command::parse_text(name, args).expect("fixture command parses");
    doc.execute(command).expect("fixture edit succeeds")
}

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("swing"));
    edit(&mut doc, "track add", &["lead"]);
    doc
}

fn swing(doc: &mut Document, ids: &[&str], grid: &str, amount: &str) -> Outcome {
    edit(
        doc,
        "note swing",
        &[ids, &["--grid", grid, "--amount", amount]].concat(),
    )
}

fn notes(doc: &Document) -> impl Iterator<Item = &Note> {
    doc.project()
        .notes_in("t1", None, None)
        .expect("fixture track exists")
}

fn starts(doc: &Document) -> Vec<Ticks> {
    notes(doc).map(Note::start).collect()
}

fn ticks(count: i64) -> Ticks {
    Ticks::try_from(count as f64 / 960.0).expect("fixture time fits")
}

#[test]
fn makes_sixteenths_shuffle_without_stacking_the_delay() {
    let mut doc = fixture();
    for (start, vel) in [
        ("0", "90"),
        ("0.25", "80"),
        ("0.5", "70"),
        ("0.75", "60"),
        ("1", "50"),
        ("1.25", "40"),
        ("1.5", "30"),
        ("1.75", "20"),
    ] {
        edit(
            &mut doc,
            "note add",
            &["t1", "C4", start, "0.1", "--vel", vel],
        );
    }
    let before = doc.project().clone();
    let ids = ["n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8"];
    let history = doc.history_depths();
    assert!(matches!(
        swing(&mut doc, &ids, "0.25", "100"),
        Outcome::Changed {
            command: "note swing"
        }
    ));
    let triplets = [0, 320, 480, 800, 960, 1280, 1440, 1760].map(ticks);
    assert_eq!(starts(&doc), triplets);
    for (original, swung) in before.notes_in("t1", None, None).unwrap().zip(notes(&doc)) {
        assert_eq!(
            (swung.id(), swung.pitch(), swung.length(), swung.vel()),
            (
                original.id(),
                original.pitch(),
                original.length(),
                original.vel()
            )
        );
    }
    assert_eq!(doc.history_depths(), (history.0 + 1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();

    swing(&mut doc, &ids, "1/16", "100");
    assert_eq!(starts(&doc), triplets);
    swing(&mut doc, &ids, "0.25", "50");
    assert_eq!(
        starts(&doc),
        [0, 280, 480, 760, 960, 1240, 1440, 1720].map(ticks)
    );
    swing(&mut doc, &ids, "0.25", "0");
    assert_eq!(doc.project(), &before);
}

#[test]
fn two_tick_steps_stay_straight_and_keep_the_later_line_tie() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C4", "0.002", "0.1"]);
    edit(&mut doc, "note add", &["t1", "D4", "0.003", "0.1"]);
    for _ in 0..2 {
        swing(&mut doc, &["n1", "n2"], "0.002", "100");
        assert_eq!(starts(&doc), [2, 4].map(ticks));
    }
}

#[test]
fn a_one_tick_grid_handles_starts_at_both_timeline_limits() {
    let mut doc = fixture();
    let limit = 1_i64 << 51;
    for start in [0, 1, limit - 1, limit] {
        let start = ticks(start).beats().to_string();
        edit(&mut doc, "note add", &["t1", "C4", &start, "0.001"]);
    }
    swing(&mut doc, &["n1", "n2", "n3", "n4"], "0.001", "100");
    assert_eq!(starts(&doc), [0, 1, limit - 1, limit].map(ticks));
}

#[test]
fn snaps_loose_starts_and_matches_quantize_at_zero_amount() {
    let mut doc = fixture();
    for start in ["0.02", "0.27", "0.49", "0.375"] {
        edit(&mut doc, "note add", &["t1", "C4", start, "0.1"]);
    }
    let ids = ["n1", "n2", "n3", "n4"];
    let mut quantized = Document::new(doc.project().clone());
    edit(
        &mut quantized,
        "note quantize",
        &[&ids[..], &["--grid", "0.25"]].concat(),
    );
    swing(&mut doc, &ids, "0.25", "60");
    assert_eq!(starts(&doc), [0, 288, 480, 480].map(ticks));
    swing(&mut doc, &ids, "0.25", "0");
    assert_eq!(doc.project(), quantized.project());
}

#[test]
fn falls_back_to_a_slot_inside_the_first_pass_of_a_repeated_clip() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "0", "0.3"]);
    edit(&mut doc, "clip loop", &["c1", "2"]);
    for start in ["0.15", "0.26"] {
        edit(&mut doc, "note add", &["t1", "C4", start, "0.1"]);
    }
    // Their nearest line at 240 would swing to 320, beyond the first pass at 288.
    swing(&mut doc, &["n1", "n2"], "0.25", "100");
    assert_eq!(starts(&doc), [0, 0].map(ticks));
    let (_, clip) = doc.project().clip("c1").unwrap();
    assert_eq!(
        (clip.start(), clip.length(), clip.loops()),
        (ticks(0), ticks(288), 2)
    );
}

#[test]
fn admits_delayed_slots_at_the_clip_start_but_ranks_slots_by_grid_line() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "0.3", "0.4"]);
    for start in ["0.32", "0.4"] {
        edit(&mut doc, "note add", &["t1", "C4", start, "0.1"]);
    }
    // The odd line is before the clip but its delayed position fits. The second note
    // is closer to that delayed position, but not to its line.
    swing(&mut doc, &["n1", "n2"], "0.25", "100");
    assert_eq!(starts(&doc), [320, 480].map(ticks));
}

#[test]
fn leaves_the_start_unchanged_when_no_slot_fits() {
    let mut doc = fixture();
    edit(&mut doc, "clip add", &["t1", "0.34", "0.1"]);
    edit(&mut doc, "clip loop", &["c1", "2"]);
    edit(&mut doc, "note add", &["t1", "C4", "0.35", "0.1"]);
    let before = doc.project().clone();
    swing(&mut doc, &["n1"], "0.25", "100");
    assert_eq!(doc.project(), &before);
}

#[test]
fn rejects_bad_arguments_without_editing_the_project_or_history() {
    let mut doc = fixture();
    edit(&mut doc, "note add", &["t1", "C4", "0.25", "0.1"]);
    let before = doc.project().clone();
    let history = doc.history_depths();
    let revision = doc.revision();
    for (ids, code) in [
        (["n1", "n9"], "unknown_note"),
        (["n1", "n1"], "invalid_argument"),
    ] {
        let command = Command::parse_text(
            "note swing",
            &[ids[0], ids[1], "--grid", "0.25", "--amount", "100"],
        )
        .unwrap();
        assert_eq!(doc.execute(command).unwrap_err().code(), code);
        assert_eq!(doc.project(), &before);
        assert_eq!(doc.history_depths(), history);
        assert_eq!(doc.revision(), revision);
    }
    for args in [
        json!({"note": ["n1"], "grid": 0.25, "amount": 101}),
        json!({"note": ["n1"], "grid": 0.25}),
        json!({"note": ["n1"], "amount": 100}),
        json!({"note": ["n1"], "grid": 0.0005, "amount": 100}),
    ] {
        let error = Command::parse_wire(json!({"cmd": "note swing", "args": args})).unwrap_err();
        assert_eq!(error.code(), "invalid_argument");
    }
}
