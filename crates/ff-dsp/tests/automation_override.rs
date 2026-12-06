//! An off lane renders exactly like no lane.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project};
use ff_dsp::render;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

#[test]
fn disabling_a_fade_renders_the_base_and_enabling_it_restores_the_fade() {
    let mut doc = Document::new(Project::new("offline override"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "4"]);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    let samples = |doc: &Document| {
        render(doc.project(), Some(0.0))
            .into_iter()
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    };
    let base = samples(&doc);
    assert!(base.iter().any(|&bits| f32::from_bits(bits).abs() > 0.01));
    edit(&mut doc, "automation set", &["t1", "volume", "0", "-12"]);
    edit(&mut doc, "automation set", &["t1", "volume", "4", "-36"]);
    let active = samples(&doc);
    assert_ne!(active, base);

    edit(&mut doc, "automation enable", &["t1", "volume", "off"]);
    assert_eq!(samples(&doc), base);
    edit(&mut doc, "automation enable", &["t1", "volume", "on"]);
    assert_eq!(samples(&doc), active);
}
