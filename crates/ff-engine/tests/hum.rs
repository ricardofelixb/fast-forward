//! Synthetic capture and independently stepped live output.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "hum/kit.rs"]
mod kit;
#[path = "support/hum.rs"]
mod signal;
#[path = "hum/take.rs"]
mod take;

use ff_core::{Command, Document, Project};
use ff_dsp::HumSpan;
use ff_engine::live::{EngineInput, HumClock, HumStamp, HumWorker, LiveEngine, TransportCommand};

use signal::tone;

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

struct Singer {
    worker: HumWorker,
    clock: HumClock,
    frame: u64,
}

impl Singer {
    fn enable(input: &mut EngineInput) -> Self {
        let worker = input.enable_hum().expect("hum enabled");
        let clock = worker.clock();
        Self {
            worker,
            clock,
            frame: 0,
        }
    }

    fn push(&mut self, stamp: HumStamp, samples: &[f32]) {
        self.worker.push(
            stamp,
            HumSpan {
                generation: 1,
                first_frame: self.frame,
                rate: 44_100,
                discontinuity: false,
                samples,
            },
        );
        self.frame += samples.len() as u64;
    }

    fn sing(&mut self, samples: &[f32]) {
        self.push(
            self.clock.stamp().expect("output acknowledged the reset"),
            samples,
        );
    }
}

fn render(output: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    output.process(&mut out);
    out
}

fn level(output: &mut LiveEngine) -> f32 {
    let mut samples = [0.0; 4096];
    output.process(&mut samples);
    samples[4095]
}

#[test]
fn hum_handoff_rejects_queued_samples_from_a_disconnected_attachment() {
    let doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut previous = Singer::enable(&mut input);
    let _ = level(&mut output);
    previous.sing(&tone(69));
    assert!(level(&mut output).abs() > 0.1);
    let old_stamp = previous.clock.stamp().unwrap();
    previous.sing(&[0.0; 4096]); // Leave an equal-pitch off queued at disconnect.
    drop(previous);
    let mut next = Singer::enable(&mut input);
    assert!(level(&mut output).abs() < f32::EPSILON);
    next.push(old_stamp, &tone(69));
    assert!(level(&mut output).abs() < f32::EPSILON);
    next.sing(&tone(69));
    assert!(level(&mut output).abs() > 0.1);
}

#[test]
fn hum_handoff_releases_on_full_ring_even_if_the_worker_goes_silent() {
    let doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    let _ = level(&mut output);
    let note = tone(69);
    let silence = [0.0; 4096];
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
    singer.sing(&silence);
    for _ in 0..15 {
        singer.sing(&note);
        singer.sing(&silence);
    }
    singer.sing(&note);
    assert_eq!(singer.worker.dropped(), 0);
    let old = singer.clock.stamp().unwrap();
    singer.sing(&silence); // Off cannot fit. Leave the producer connected but silent.
    assert_eq!(singer.worker.dropped(), 1);
    assert!(singer.clock.stamp().is_none());
    assert!(level(&mut output).abs() < f32::EPSILON);
    assert!(level(&mut output).abs() < f32::EPSILON);
    singer.push(old, &note);
    assert!(level(&mut output).abs() < f32::EPSILON);
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
}

#[test]
fn hum_handoff_fences_stale_evidence_on_transport_and_route_changes() {
    let doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    let _ = level(&mut output);
    let mut removed = Document::new(doc.project().clone());
    edit(&mut removed, "track remove", &["t2"]);
    let note = tone(69);
    for reset in 0..7 {
        singer.sing(&note);
        assert!(level(&mut output).abs() > 0.1, "before reset {reset}");
        let old = singer.clock.stamp().unwrap();
        singer.sing(&[0.0; 4096]);
        singer.sing(&note); // Queued equal-pitch off and on.
        match reset {
            0 => input.transport(TransportCommand::Seek("2".parse().unwrap())),
            1 => input.transport(TransportCommand::Stop),
            2 => assert!(input.arm("t2")),
            3 => input.update(removed.project()),
            4 => input.reset(doc.project()),
            5 => singer.worker.discontinuity(),
            6 => {
                singer.frame += 1; // Implicit capture gap with no further input.
                singer.sing(&note);
            }
            _ => unreachable!(),
        }
        assert!(level(&mut output).abs() < f32::EPSILON, "at reset {reset}");
        singer.push(old, &note);
        assert!(
            level(&mut output).abs() < f32::EPSILON,
            "after reset {reset}"
        );
    }
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
}

#[test]
fn hum_handoff_fences_held_and_queued_keys_when_a_loop_wraps() {
    let mut doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    input.transport(TransportCommand::Seek("2".parse().unwrap()));
    input.transport(TransportCommand::Play);
    output.process(&mut []);
    let note = tone(69);
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
    let old = singer.clock.stamp().unwrap();
    singer.sing(&[0.0; 4096]);
    singer.sing(&note);

    // Moving the loop end behind the playhead makes it wrap before draining the edges.
    edit(&mut doc, "loop set", &["0", "1"]);
    edit(&mut doc, "loop on", &[]);
    input.update(doc.project());
    assert!(level(&mut output).abs() < f32::EPSILON);
    singer.push(old, &note);
    assert!(level(&mut output).abs() < f32::EPSILON);
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
}

#[test]
fn hum_handoff_leaves_an_equal_pitch_patch_audition_sounding() {
    let mut doc = direct();
    edit(&mut doc, "master limiter", &["off"]);
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let (mut reference, mut reference_input) = engine::new(doc.project(), 48_000);
    for client in [&mut input, &mut reference_input] {
        client
            .audition("lead", Some("A4".parse().unwrap()), Some(48), None, None)
            .unwrap();
    }
    let mut matches_audition = |output: &mut LiveEngine| {
        // Skip the direct voice's 5 ms release plus the master's 1 ms delay.
        const TAIL_SAMPLES: usize = (240 + 48) * 2;
        let baseline = render(&mut reference, 2048);
        assert!(baseline.iter().any(|s| s.abs() > 0.001));
        let actual = render(output, 2048);
        actual[TAIL_SAMPLES..]
            .iter()
            .zip(&baseline[TAIL_SAMPLES..])
            .all(|(a, b)| a.to_bits() == b.to_bits())
    };
    assert!(matches_audition(&mut output));
    let mut singer = Singer::enable(&mut input);
    assert!(matches_audition(&mut output));
    singer.sing(&tone(69));
    assert!(!matches_audition(&mut output));
    input.disable_hum();
    assert!(matches_audition(&mut output));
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
