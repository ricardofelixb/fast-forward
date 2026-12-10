//! Exercise live CLAP input and assignment changes without audio devices.
#![forbid(unsafe_code)]

#[path = "support/plugin.rs"]
mod plugin;

use ff_core::{Command, Document, Project, Ticks};
use ff_engine::live::{LiveEngine, TransportCommand};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid command"))
        .expect("apply edit");
}

fn keys() -> Document {
    let mut doc = Document::new(Project::new("keys"));
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["keys"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    doc
}

#[test]
fn stopped_keys_disconnect_and_record_into_editable_notes() {
    if !plugin::in_fixture("stopped_keys_disconnect_and_record_into_editable_notes") {
        return;
    }
    let mut doc = keys();
    let (mut live, mut input) = LiveEngine::new(doc.project(), 48_000, Default::default());
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 256];
    let velocity = 60.0_f32 / 127.0;
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    assert!(!input.status().playing);
    assert!(out[..48].iter().all(|frame| *frame == [0.0; 2]));
    assert_eq!(out[48][0].to_bits(), velocity.to_bits());
    midi.handle(&[0x80, 60, 0]);
    live.process(out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (1.0_f32 / 128.0).to_bits());
    assert!(out[51..].iter().all(|frame| *frame == [0.0; 2]));

    assert!(input.record());
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), velocity.to_bits());
    drop(midi);
    live.process(out[..64].as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (1.0_f32 / 128.0).to_bits());
    assert!(input.record());
    live.process(out.as_flattened_mut());
    assert!(input.commit_recording(&mut doc).unwrap());
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].pitch().midi(), notes[0].vel()), (60, 60));
    input.transport(TransportCommand::Seek(Ticks::ZERO));
    live.process(out.as_flattened_mut());
    assert!(out[..48].iter().all(|frame| *frame == [0.0; 2]));
    assert!(
        out[48..240]
            .iter()
            .all(|frame| frame[0].to_bits() == velocity.to_bits())
    );
    assert_eq!(out[240][0].to_bits(), (1.0_f32 / 128.0).to_bits());
}

#[test]
fn loop_preview_adopts_its_gate_without_releasing_a_held_key() {
    if !plugin::in_fixture("loop_preview_adopts_its_gate_without_releasing_a_held_key") {
        return;
    }
    let mut doc = keys();
    edit(&mut doc, "loop set", &["0", "0.016666666666666666"]);
    edit(&mut doc, "loop on", &[]);
    let (mut live, mut input) = LiveEngine::new(doc.project(), 48_000, Default::default());
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 256];
    assert!(input.record());
    live.process(out[..96].as_flattened_mut());
    midi.handle(&[0x90, 60, 60]);
    live.process(out[..32].as_flattened_mut());
    midi.handle(&[0x80, 60, 0]);
    live.process(out[..32].as_flattened_mut());
    live.process(out[..96].as_flattened_mut());
    // Preview at tick 4 (frame 64), off at tick 6 (frame 96).
    midi.handle(&[0x90, 60, 30]);
    live.process(out[..80].as_flattened_mut());
    assert!(input.commit_recording(&mut doc).unwrap());
    live.process(out[..128].as_flattened_mut());
    let held = 30.0_f32 / 127.0;
    let both = held + 60.0_f32 / 127.0;
    assert_eq!(out[31][0].to_bits(), held.to_bits());
    assert!(
        out[32..64]
            .iter()
            .all(|frame| frame[0].to_bits() == both.to_bits())
    );
    assert!(
        out[64..]
            .iter()
            .take(64)
            .all(|frame| frame[0].to_bits() == held.to_bits())
    );
}
