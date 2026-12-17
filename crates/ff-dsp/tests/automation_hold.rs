//! Keyboard hold applies to scheduled native notes, without rewriting their gates.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project};
use ff_dsp::{SAMPLE_RATE, render};

const BEAT: usize = SAMPLE_RATE as usize / 2 * 2;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

#[test]
fn hold_extends_the_render_until_pedal_up_but_disabling_it_restores_the_baseline() {
    let mut doc = Document::new(Project::new("hold fixture"));
    edit(&mut doc, "tempo set", &["120"]);
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    let tail = Some(0.5);
    let baseline = render(doc.project(), tail);

    // Hold turns on at the exact note-off frame, and releases two beats later.
    edit(&mut doc, "automation set", &["t1", "hold", "1", "1"]);
    edit(&mut doc, "automation set", &["t1", "hold", "3", "0"]);
    let held = render(doc.project(), tail);
    assert_eq!(held.len(), 4 * BEAT);
    assert_eq!(&baseline[..BEAT], &held[..BEAT]);
    assert!(held[2 * BEAT..3 * BEAT].iter().any(|x| x.abs() > 0.01));
    assert!(held[3 * BEAT..].iter().any(|x| x.abs() > 0.01));
    assert!(held[held.len() - 100..].iter().all(|x| x.abs() < 1e-5));

    edit(&mut doc, "automation enable", &["t1", "hold", "off"]);
    assert_eq!(render(doc.project(), tail), baseline);
}
