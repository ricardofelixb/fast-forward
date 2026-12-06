//! Quantize note starts through the command interface.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Note, Outcome, Project, Ticks};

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
