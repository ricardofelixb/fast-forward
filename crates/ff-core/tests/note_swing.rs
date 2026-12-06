//! Swing note starts through the command interface.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Note, Outcome, Project, Ticks};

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

    swing(&mut doc, &ids, "0.25", "100");
    assert_eq!(starts(&doc), triplets);
    swing(&mut doc, &ids, "0.25", "50");
    assert_eq!(
        starts(&doc),
        [0, 280, 480, 760, 960, 1240, 1440, 1720].map(ticks)
    );
    swing(&mut doc, &ids, "0.25", "0");
    assert_eq!(doc.project(), &before);
}
