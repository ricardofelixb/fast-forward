//! Keyboard hold applies to scheduled native notes, without rewriting their gates.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, render};

// Interleaved stereo at 120 BPM.
const BEAT: usize = SAMPLE_RATE as usize;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn short_note() -> Document {
    let mut doc = Document::new(Project::new("hold fixture"));
    edit(&mut doc, "tempo set", &["120"]);
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    doc
}

#[test]
fn hold_extends_the_render_until_pedal_up_but_disabling_it_restores_the_baseline() {
    let mut doc = short_note();
    let tail = Some(0.5);
    let baseline = render(doc.project(), tail);
    let original_note = doc.project().tracks()[0].notes()[0].clone();

    // Hold turns on at the exact note-off frame, and releases two beats later.
    edit(&mut doc, "automation set", &["t1", "hold", "1", "1"]);
    edit(&mut doc, "automation set", &["t1", "hold", "3", "0"]);
    let held = render(doc.project(), tail);
    assert_eq!(doc.project().tracks()[0].notes()[0], &original_note);
    assert_eq!(held.len(), 4 * BEAT);
    assert_eq!(&baseline[..BEAT], &held[..BEAT]);
    assert!(held[2 * BEAT..3 * BEAT].iter().any(|x| x.abs() > 0.01));
    assert!(held[3 * BEAT..].iter().any(|x| x.abs() > 0.01));
    assert!(held[held.len() - 100..].iter().all(|x| x.abs() < 1e-5));

    edit(&mut doc, "automation enable", &["t1", "hold", "off"]);
    assert_eq!(render(doc.project(), tail), baseline);
}

#[test]
fn hold_does_not_catch_a_note_that_is_already_releasing_or_ends_at_pedal_up() {
    for (down, up) in [("1.001", "3"), ("0", "1")] {
        let mut doc = short_note();
        let baseline = render(doc.project(), None);
        edit(&mut doc, "automation set", &["t1", "hold", down, "1"]);
        edit(&mut doc, "automation set", &["t1", "hold", up, "0"]);
        assert_eq!(render(doc.project(), None), baseline);
    }
}

#[test]
fn render_prerolls_the_pedal_but_releases_held_notes_at_the_range_end() {
    let mut doc = short_note();
    edit(&mut doc, "automation set", &["t1", "hold", "0", "1"]);
    let terminal = render(doc.project(), None);
    assert!(
        terminal.len() < 2 * BEAT,
        "an open pedal must not extend a natural render indefinitely"
    );
    edit(&mut doc, "automation set", &["t1", "hold", "4", "0"]);
    let mut range = Render::range(
        doc.project(),
        Ticks::try_from(1.5).unwrap(),
        Some(Ticks::try_from(2.0).unwrap()),
        Some(0.5),
        SAMPLE_RATE,
    );
    let mut passage = vec![0.0; range.max_frames() * 2];
    assert_eq!(range.read(&mut passage) * 2, 3 * BEAT / 2);
    assert!(passage[..BEAT / 2].iter().any(|x| x.abs() > 0.01));
    assert!(passage[BEAT..].iter().all(|x| x.abs() < 1e-5));
}
