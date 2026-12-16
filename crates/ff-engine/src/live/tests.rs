use std::sync::Arc;

use ff_core::Command;
use ff_dsp::HumSpan;

use super::{Document, LiveEngine, MidiNote, Project};

#[path = "../../tests/support/hum.rs"]
mod signal;

fn audition_tone(name: &str) -> Document {
    let mut doc = Document::new(Project::new(name));
    for (name, args) in [
        ("patch new", &["direct"][..]),
        ("cable add", &["direct", "note.vel", "out.in"]),
        ("track add", &["one", "--patch", "direct"]),
        ("note add", &["t1", "C4", "0", "4"]),
    ] {
        doc.execute(Command::parse_text(name, args).expect("known tone fixture command"))
            .expect("the tone fixture edits are valid");
    }
    doc
}

#[test]
fn history_maps_each_frame_in_the_latest_thirty_seconds_across_loops() {
    let mut doc = audition_tone("looped playback");
    for (name, args) in [("loop set", &["0", "4"][..]), ("loop on", &[][..])] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let rate = 8_000;
    let (engine, mut input) = LiveEngine::new(doc.project(), rate, Arc::default());
    let mut engine = engine.with_history(&mut input);
    input.transport(super::TransportCommand::Play);
    let mut out = [0.0; 128];
    for _ in 0..(45 * rate / 64) {
        engine.process(&mut out);
        input.reclaim();
    }
    let window = input.history.as_mut().unwrap().window(30.0).unwrap();
    assert_eq!(window.samples.len(), 30 * rate as usize);
    let mut frame = 15 * rate as usize;
    assert_eq!(window.segments.len(), 16);
    for span in &window.segments {
        assert_eq!(span.cause, super::Cause::Loop);
        for offset in 0..span.frames {
            let expected = ((frame + offset) % (2 * rate as usize)) as f64 * 2.0 / f64::from(rate);
            assert!((span.beat_at(offset) - expected).abs() < 1e-10);
        }
        frame += span.frames;
    }
    assert_eq!(frame, 45 * rate as usize);
}

#[test]
fn audition_trim_ramps_the_live_mix_and_back_to_unity() {
    let doc = audition_tone("audition");
    let (mut engine, mut input) = LiveEngine::new(doc.project(), 48_000, Arc::default());
    let (mut dry, mut dry_input) = LiveEngine::new(doc.project(), 48_000, Arc::default());
    input.transport(super::TransportCommand::Play);
    dry_input.transport(super::TransportCommand::Play);
    let reference = &mut [0.0; 1024];
    let out = &mut [0.0; 1024];
    engine.process(out);
    dry.process(reference);
    for (db, from, to) in [(-6.0, 1.0, 0.501_187), (0.0, 0.501_187, 1.0)] {
        input.set_audition_trim(db);
        engine.process(out);
        dry.process(reference);
        for (i, (sample, dry_sample)) in out.iter().zip(reference.iter()).enumerate() {
            assert!(dry_sample.abs() > 0.1);
            let fraction = ((i / 2 + 1) as f32 / 480.0).min(1.0);
            let expected = dry_sample * (from + fraction * (to - from));
            assert!((sample - expected).abs() < 0.000_01);
        }
    }
}

#[test]
fn opening_a_song_clears_the_previous_audition_trim() {
    let first = audition_tone("first song");
    let second = audition_tone("second song");
    let (mut engine, mut input) = LiveEngine::new(first.project(), 48_000, Arc::default());
    let (mut dry, mut dry_input) = LiveEngine::new(first.project(), 48_000, Arc::default());
    let mut out = [0.0; 1024];
    let mut reference = [0.0; 1024];
    input.set_audition_trim(-12.0);
    engine.process(&mut out);

    for input in [&mut input, &mut dry_input] {
        input.reset(second.project());
        input.transport(super::TransportCommand::Play);
    }
    engine.process(&mut out);
    dry.process(&mut reference);
    assert!(reference[1023].abs() > 0.1);
    assert!(
        (out[1023] - reference[1023]).abs() < 0.000_01,
        "new song has level {}, expected {} with no trim",
        out[1023],
        reference[1023]
    );

    // The same trim must be accepted again for a new comparison.
    input.set_audition_trim(-12.0);
    engine.process(&mut out);
    dry.process(&mut reference);
    assert!((out[1023] - reference[1023] * 0.251_188_64).abs() < 0.000_01);
}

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
