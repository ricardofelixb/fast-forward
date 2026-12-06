//! Synthetic capture and independently stepped live output.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::HumSpan;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("test command"))
        .expect("test edit");
}

fn direct() -> Document {
    let mut doc = Document::new(Project::new("live hum"));
    edit(&mut doc, "patch new", &["direct"]);
    edit(&mut doc, "cable add", &["direct", "note.vel", "out.in"]);
    edit(&mut doc, "track add", &["one", "--patch", "direct"]);
    edit(&mut doc, "track add", &["two", "--patch", "direct"]);
    doc
}

fn tone(midi: u8) -> Vec<f32> {
    let hz = 440.0 * 2.0_f32.powf((f32::from(midi) - 69.0) / 12.0);
    (0..4096_u16)
        .map(|i| 0.3 * (std::f32::consts::TAU * hz * f32::from(i) / 44_100.0).sin())
        .collect()
}

#[test]
fn hum_handoff_mutes_equal_pitch_midi_and_requires_a_new_on() {
    let doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut samples = [0.0; 4096];
    midi.handle(&[0x90, 69, 90]);
    output.process(&mut samples);
    assert!(samples.last().unwrap().abs() > 0.1);

    let mut hum = input.enable_hum().unwrap();
    let clock = hum.clock();
    output.process(&mut samples);
    assert!(samples.last().unwrap().abs() < f32::EPSILON);
    hum.push(
        clock.stamp().unwrap(),
        HumSpan {
            generation: 1,
            first_frame: 0,
            rate: 44_100,
            discontinuity: false,
            samples: &tone(69),
        },
    );
    midi.handle(&[0x80, 69, 0]);
    midi.handle(&[0x90, 69, 1]);
    output.process(&mut samples);
    let held = samples.last().unwrap().to_bits();
    assert!(samples.last().unwrap().abs() > 0.1);
    midi.handle(&[0x80, 69, 0]);
    output.process(&mut samples);
    assert_eq!(samples.last().unwrap().to_bits(), held);

    input.disable_hum();
    midi.handle(&[0x90, 69, 90]);
    output.process(&mut samples);
    assert!(samples.last().unwrap().abs() < f32::EPSILON);
    midi.handle(&[0x80, 69, 0]);
    output.process(&mut samples);
    assert!(samples.last().unwrap().abs() < f32::EPSILON);
    midi.handle(&[0x90, 69, 90]);
    output.process(&mut samples);
    assert!(samples.last().unwrap().abs() > 0.1);
}
