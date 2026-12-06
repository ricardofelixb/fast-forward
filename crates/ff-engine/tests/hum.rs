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

use signal::{REST, tone};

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
fn hum_ignores_the_live_metronome_alone_and_over_a_sustained_voice() {
    use std::f32::consts::TAU;

    use ff_dsp::HumNoteStream;

    let mut doc = Document::new(Project::new("click bleed"));
    doc.execute(Command::TempoSet { bpm: 120.0 }).unwrap();
    let rate = 48_000;
    let (mut output, mut input) = engine::new(doc.project(), rate);
    input.click(true);
    input.transport(TransportCommand::Play);
    let click = render(&mut output, 120_000);
    for singing in [false, true] {
        let mut dsp = HumNoteStream::default();
        let mut edges = Vec::new();
        for (block, output) in click.chunks(128).enumerate() {
            let start = block * 64;
            let mut pcm = [0.0; 64];
            for (i, (x, stereo)) in pcm.iter_mut().zip(output.as_chunks::<2>().0).enumerate() {
                let frame = start + i;
                let phase = TAU * 185.0 * frame as f32 / rate as f32;
                *x = stereo[0];
                if singing && (4_800..100_800).contains(&frame) {
                    *x += 0.22 * (phase.sin() + 0.4 * (2.0 * phase).sin());
                }
            }
            dsp.push(
                HumSpan {
                    generation: 1,
                    first_frame: start as u64,
                    rate,
                    discontinuity: false,
                    samples: &pcm[..output.len() / 2],
                },
                |edge| edges.push((edge.pitch, edge.velocity)),
            );
        }
        if singing {
            assert_eq!(edges, [(54, 100), (54, 0)]);
        } else {
            assert!(edges.is_empty(), "{edges:?}");
        }
    }
}

#[test]
fn capture_decision_and_output_buffer_wait_are_separate() {
    use ff_dsp::HumNoteStream;

    const CAPTURE_BLOCK: usize = 64;
    let rate = 44_100;
    let pcm = tone(69);
    let mut direct_dsp = HumNoteStream::default();
    let mut decision = None;
    for (block, samples) in pcm.chunks(CAPTURE_BLOCK).enumerate() {
        direct_dsp.push(
            HumSpan {
                generation: 1,
                first_frame: (block * CAPTURE_BLOCK) as u64,
                rate,
                discontinuity: false,
                samples,
            },
            |edge| {
                assert_eq!((edge.pitch, edge.velocity), (69, 100));
                assert!(decision.replace(edge.frame).is_none());
            },
        );
    }
    let decision = usize::try_from(decision.unwrap()).unwrap();
    assert_eq!(decision, 1_499); // 34 ms since audio began, before either buffer.
    let published = decision.next_multiple_of(CAPTURE_BLOCK);
    assert_eq!(published - decision, 37);

    let mut doc = direct();
    edit(&mut doc, "master limiter", &["off"]);
    for (buffer, output_wait) in [(64, 0), (1024, 512)] {
        let (mut output, mut input) = engine::new(doc.project(), rate);
        let mut singer = Singer::enable(&mut input);
        output.process(&mut []);
        let mut heard = None;
        let mut captured = 0;
        for boundary in (0..pcm.len()).step_by(buffer) {
            while captured + CAPTURE_BLOCK <= boundary {
                singer.sing(&pcm[captured..captured + CAPTURE_BLOCK]);
                captured += CAPTURE_BLOCK;
            }
            let out = render(&mut output, buffer);
            if let Some(offset) = out
                .as_chunks::<2>()
                .0
                .iter()
                .position(|f| f[0].abs() > 1e-6)
            {
                heard = Some((boundary, offset));
                break;
            }
        }
        // The mixer has a fixed ~1 ms delay even with the limiter bypassed.
        assert_eq!(
            heard,
            Some((published + output_wait, 44)),
            "buffer {buffer}"
        );
    }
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
    previous.sing(&REST); // Leave an equal-pitch off queued at disconnect.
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
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
    singer.sing(&REST);
    for _ in 0..15 {
        singer.sing(&note);
        singer.sing(&REST);
    }
    singer.sing(&note);
    assert_eq!(singer.worker.dropped(), 0);
    let old = singer.clock.stamp().unwrap();
    singer.sing(&REST); // Off cannot fit. Leave the producer connected but silent.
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
        singer.sing(&REST);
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
    singer.sing(&REST);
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
