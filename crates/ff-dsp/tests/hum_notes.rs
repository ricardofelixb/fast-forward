//! Note edges from synthetic mono capture, without a device.
#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use ff_dsp::{HumNoteEdge, HumNoteStream, HumSpan, PitchDetector};

fn hz(midi: f64) -> f64 {
    440.0 * 2.0_f64.powf((midi - 69.0) / 12.0)
}

#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn tone(rate: u32, frames: usize, midi: f64, dbfs: f64) -> Vec<f32> {
    let gain = 2.0_f64.sqrt() * 10.0_f64.powf(dbfs / 20.0);
    let step = TAU * hz(midi) / f64::from(rate);
    (0..frames)
        .map(|frame| (gain * (step * frame as f64 + 0.37).sin()) as f32)
        .collect()
}

fn span(samples: &[f32], rate: u32, generation: u64, first_frame: u64) -> HumSpan<'_> {
    HumSpan {
        generation,
        first_frame,
        rate,
        discontinuity: false,
        samples,
    }
}

#[test]
fn hum_note_edges_attack_on_second_full_hop() {
    let rate = 48_000;
    let detector = PitchDetector::new(rate).unwrap();
    let decision = detector.window_frames() + detector.hop_frames();
    let pcm = tone(rate, decision + 4 * detector.hop_frames(), 57.49, -41.0);
    let mut stream = HumNoteStream::default();
    let mut edges = Vec::new();
    let start = 123;
    stream.push(span(&pcm[..decision - 1], rate, 7, start), |edge| {
        edges.push(edge);
    });
    assert!(edges.is_empty());
    stream.push(
        span(&pcm[decision - 1..], rate, 7, start + decision as u64 - 1),
        |edge| edges.push(edge),
    );
    assert_eq!(
        edges,
        [HumNoteEdge {
            generation: 7,
            frame: start + decision as u64,
            pitch: 57,
            velocity: 100,
        }]
    );
}
