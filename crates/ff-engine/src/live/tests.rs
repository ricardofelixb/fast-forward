use std::sync::Arc;

use ff_core::Command;
use ff_dsp::HumSpan;

use super::{Document, LiveEngine, MidiNote, Project};

#[path = "../../tests/support/hum.rs"]
mod signal;

#[test]
fn hum_handoff_recorder_refusal_drops_without_monitoring_and_resyncs() {
    let mut doc = Document::new(Project::new("full recorder"));
    for (name, args) in [
        ("patch new", &["direct"][..]),
        ("cable add", &["direct", "note.vel", "out.in"]),
        ("track add", &["one", "--patch", "direct"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let (mut engine, mut input) = LiveEngine::new(doc.project(), 48_000, Arc::default());
    let mut worker = input.enable_hum().unwrap();
    let clock = worker.clock();
    assert!(input.record());
    let mut out = [0.0; 256];
    engine.process(&mut out);
    // Fill the recorder's ring without generating thousands of detector windows.
    let on = MidiNote {
        pitch: 69,
        velocity: 100,
    };
    let off = MidiNote { velocity: 0, ..on };
    for _ in 0..4094 {
        assert!(engine.capture.note(on, 0.0));
        assert!(engine.capture.note(off, 0.0));
    }
    let samples = signal::tone(69);
    let span = HumSpan {
        generation: 1,
        first_frame: 0,
        rate: 44_100,
        discontinuity: false,
        samples: &samples,
    };
    let old = clock.stamp().unwrap();
    worker.push(old, span);
    engine.process(&mut out);
    assert_eq!(worker.dropped(), 1);
    assert!(out.iter().all(|s| s.abs() < f32::EPSILON));
    assert!(!input.commit_recording(&mut doc).unwrap());
    worker.push(old, span);
    engine.process(&mut out);
    assert!(out.iter().all(|s| s.abs() < f32::EPSILON));
    let fresh = clock.stamp().unwrap();
    worker.push(fresh, span);
    engine.process(&mut out);
    assert!(out[255].abs() > 0.1);
    worker.push(
        fresh,
        HumSpan {
            first_frame: samples.len() as u64,
            samples: &signal::REST,
            ..span
        },
    );
    for _ in 0..4 {
        engine.process(&mut out);
    }
    assert!(out.iter().all(|s| s.abs() < f32::EPSILON));
}
