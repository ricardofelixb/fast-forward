//! Pitch and timing measurements on generated stereo PCM.
#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use ff_core::AudioClip;
use ff_dsp::{ClipTransform, MAX_SHIFT_CENTS, Pcm, PitchDetector, shift_pitch};
use serde_json::json;

const RATE: u32 = 48_000;

#[expect(clippy::cast_possible_truncation, reason = "synthesize f32 PCM")]
fn sine(frame: u32, rate: u32, hz: f64) -> f32 {
    (0.25 * (TAU * hz * f64::from(frame) / f64::from(rate)).sin()) as f32
}

fn bits(pcm: &Pcm) -> impl Iterator<Item = u32> {
    pcm.frames
        .as_flattened()
        .iter()
        .map(|sample| sample.to_bits())
}

fn tone(rate: u32, len: u32) -> Pcm {
    Pcm {
        rate,
        frames: (0..len)
            .map(|frame| [sine(frame, rate, 220.0); 2])
            .collect(),
    }
}

fn rms(frames: &[[f32; 2]]) -> f64 {
    (frames
        .iter()
        .map(|frame| f64::from(frame[0]).powi(2))
        .sum::<f64>()
        / frames.len() as f64)
        .sqrt()
}

// The peak marks the arrival of an impulse even when it has sinc side lobes.
fn pulse_peak(frames: &[[f32; 2]], region: std::ops::Range<usize>) -> usize {
    region.start
        + frames[region]
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[0].abs().total_cmp(&b[0].abs()))
            .expect("the pulse search region is nonempty")
            .0
}

#[test]
fn keeps_click_onsets_on_the_input_grid() {
    let period = RATE as usize / 2;
    for first in [0, period / 2] {
        let mut input = Pcm {
            rate: RATE,
            frames: vec![[0.0; 2]; 16 * period].into_boxed_slice(),
        };
        let onsets = (first..input.frames.len()).step_by(period);
        for onset in onsets.clone() {
            input.frames[onset] = [0.9; 2];
        }
        let shifted = shift_pitch(&input, 500);
        for onset in onsets {
            let region = onset.saturating_sub(period / 2)..onset + period / 2;
            let peak = pulse_peak(&shifted.frames, region);
            assert!(
                peak.abs_diff(onset) <= RATE as usize / 200,
                "click at {onset}: output peak at {peak}"
            );
        }
    }
}

fn assert_pitch(pcm: &Pcm, start: usize, expected: f64) {
    let detector = PitchDetector::new(pcm.rate).expect("test rate is supported");
    let mono: Vec<_> = pcm.frames[start..start + detector.window_frames()]
        .iter()
        .map(|frame| frame[0])
        .collect();
    let measured = detector.estimate(&mono).expect("the tone is pitched").hz;
    let error = 1200.0 * (measured / expected).log2();
    assert!(
        error.abs() <= 3.0,
        "{measured} Hz vs {expected} Hz: {error} cents"
    );
}

#[test]
fn transposes_a_sustained_tone_without_losing_level() {
    for (rate, cents, expected) in [
        (RATE, 700, 329.627_557),
        (RATE, -500, 164.813_778),
        (RATE, 1200, 440.0),
        (RATE, -1200, 110.0),
        (44_100, 300, 261.625_565),
        (96_000, 300, 261.625_565),
    ] {
        let input = tone(rate, rate);
        let shifted = shift_pitch(&input, cents);
        assert_eq!(shifted.rate, rate);
        assert_eq!(shifted.frames.len(), input.frames.len());
        assert!(
            shifted
                .frames
                .iter()
                .all(|[l, r]| l.to_bits() == r.to_bits())
        );
        let middle = rate as usize / 4..rate as usize * 3 / 4;
        assert_pitch(&shifted, middle.start, expected);
        let level_change =
            20.0 * (rms(&shifted.frames[middle.clone()]) / rms(&input.frames[middle])).log10();
        assert!(
            level_change.abs() <= 1.0,
            "{rate} Hz, {cents} cents: {level_change} dB"
        );
    }
}

#[expect(clippy::cast_possible_truncation, reason = "synthesize f32 PCM")]
fn tremolo_tone(hz: f64, depth: f64, harmonics: u32) -> Pcm {
    Pcm {
        rate: RATE,
        frames: (0..4 * RATE)
            .map(|frame| {
                let phase = TAU * f64::from(frame) / f64::from(RATE);
                let carrier: f64 = (1..=harmonics)
                    .map(|n| (220.0 * phase * f64::from(n)).sin() / f64::from(n))
                    .sum();
                let sample = 0.3 * (1.0 + depth * (hz * phase).sin()) * carrier;
                [sample as f32; 2]
            })
            .collect(),
    }
}

#[test]
fn preserves_tremolo_level() {
    let middle = RATE as usize..3 * RATE as usize;
    let block = RATE as usize / 100;
    // A downward shift puts fewer cycles in a block, increasing RMS variation.
    for (harmonics, cents, limit_db) in [(1, 500, 1.0), (20, 500, 1.0), (20, -500, 2.0)] {
        for (hz, depth) in [(5.0, 0.3), (5.0, 0.6), (8.0, 0.3)] {
            let input = tremolo_tone(hz, depth, harmonics);
            let shifted = shift_pitch(&input, cents);
            let worst = input.frames[middle.clone()]
                .chunks_exact(block)
                .zip(shifted.frames[middle.clone()].chunks_exact(block))
                .map(|(before, after)| (20.0 * (rms(after) / rms(before)).log10()).abs())
                .max_by(f64::total_cmp)
                .expect("the middle two seconds contain 10 ms blocks");
            assert!(
                worst <= limit_db,
                "{harmonics} harmonics, {cents} cents, {hz} Hz tremolo at depth {depth}: {worst} dB"
            );
        }
    }
}

#[test]
fn swing_keeps_sustained_bass_level_with_and_without_transposition() {
    let input = Pcm {
        rate: RATE,
        frames: (0..4 * RATE)
            .map(|frame| [sine(frame, RATE, 55.0) + sine(frame, RATE, 220.0); 2])
            .collect(),
    };
    for (cents, period) in [(0, 873), (200, 778)] {
        for amount in [1.0, 60.0] {
            let clip: AudioClip = serde_json::from_value(json!({
                "file": "bass.wav", "seconds": 4.0, "offset": 0.0, "gain_db": 0.0,
                "pitch_cents": cents, "swing": {"grid": "1/16", "amount": amount}
            }))
            .unwrap();
            let swung = ClipTransform::for_clip(&clip, 120.0)
                .unwrap()
                .prepare(&input);
            // Slide a one-period RMS window through the middle two seconds to
            // catch brief dips without measuring the clip's start and end ramps.
            let (low, high) = swung.frames[RATE as usize..3 * RATE as usize]
                .windows(period)
                .step_by(24)
                .map(rms)
                .fold((f64::INFINITY, 0.0_f64), |(low, high), value| {
                    (low.min(value), high.max(value))
                });
            let variation = 20.0 * (high / low).log10();
            assert!(
                variation <= 1.0,
                "{amount}% swing at {cents} cents: {variation:.2} dB"
            );
        }
    }
}

#[test]
fn keeps_clip_dimensions_and_samples_bounded() {
    for len in [0, 1, RATE / 100, RATE, RATE * 33 / 10] {
        let mut input = tone(RATE, len);
        // Full-scale steps overshoot under sinc interpolation before output clipping.
        for sample in input.frames.as_flattened_mut() {
            *sample = sample.signum();
        }
        for cents in [-1200, 700] {
            let shifted = shift_pitch(&input, cents);
            assert_eq!(shifted.rate, input.rate);
            assert_eq!(shifted.frames.len(), input.frames.len());
            assert!(
                shifted
                    .frames
                    .as_flattened()
                    .iter()
                    .all(|x| (-1.0..=1.0).contains(x))
            );
        }
    }
}

#[test]
fn zero_shift_preserves_bits_and_nonzero_shift_is_deterministic() {
    let mut input = tone(RATE, RATE / 8);
    input.frames[0] = [-0.0, f32::MIN_POSITIVE];
    let unchanged = shift_pitch(&input, 0);
    assert_eq!(unchanged.rate, input.rate);
    assert!(bits(&unchanged).eq(bits(&input)));
    assert!(bits(&shift_pitch(&input, 123)).eq(bits(&shift_pitch(&input, 123))));
    assert_eq!(MAX_SHIFT_CENTS, 1200);
    for sign in [-1, 1] {
        let limit = shift_pitch(&input, sign * MAX_SHIFT_CENTS);
        let clamped = shift_pitch(&input, sign * 5000);
        assert!(bits(&limit).eq(bits(&clamped)));
    }
}

#[test]
fn silence_stays_silent() {
    let silence = Pcm {
        rate: RATE,
        frames: vec![[0.0; 2]; RATE as usize].into_boxed_slice(),
    };
    let shifted = shift_pitch(&silence, 700);
    assert_eq!(shifted.frames.len(), silence.frames.len());
    assert!(
        shifted
            .frames
            .as_flattened()
            .iter()
            .all(|&sample| sample == 0.0)
    );
}

#[test]
fn transposes_a_stereo_loop_without_changing_its_pulse_spacing() {
    let period = RATE / 2;
    let notes = [220.0, 196.0, 247.0, 220.0];
    let input = Pcm {
        rate: RATE,
        frames: notes
            .into_iter()
            .flat_map(|hz| {
                (0..period).map(move |frame| {
                    let note = sine(frame, RATE, hz) * 0.5;
                    let sample = if frame == period / 4 {
                        note + 0.85
                    } else {
                        note
                    };
                    [sample, -sample]
                })
            })
            .collect(),
    };
    let shifted = shift_pitch(&input, 500);
    assert_eq!(shifted.frames.len(), input.frames.len());
    let mut previous: Option<usize> = None;
    for (index, hz) in notes.into_iter().enumerate() {
        let start = index * period as usize;
        assert_pitch(
            &shifted,
            start + period as usize / 2,
            hz * 2.0_f64.powf(5.0 / 12.0),
        );
        let peak = pulse_peak(&shifted.frames, start..start + period as usize);
        assert!(
            shifted.frames[peak][0].abs() > 0.2,
            "missing pulse in beat {index}"
        );
        assert!(peak.abs_diff(start + period as usize / 4) <= RATE as usize / 200);
        if let Some(last) = previous {
            assert!((peak - last).abs_diff(period as usize) <= RATE as usize / 200);
        }
        previous = Some(peak);
    }
    assert!(rms(&shifted.frames) > 0.07);
    assert!(shifted.frames.iter().all(|[l, r]| (l + r).abs() <= 1e-6));
}
