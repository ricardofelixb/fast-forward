//! Pitch and timing measurements on generated stereo PCM.
#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use ff_dsp::{Pcm, PitchDetector, shift_pitch};

const RATE: u32 = 48_000;

#[expect(clippy::cast_possible_truncation, reason = "synthesize f32 PCM")]
fn sine(frame: u32, rate: u32, hz: f64) -> f32 {
    (0.25 * (TAU * hz * f64::from(frame) / f64::from(rate)).sin()) as f32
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
    let mut input = Pcm {
        rate: RATE,
        frames: vec![[0.0; 2]; 8 * period].into_boxed_slice(),
    };
    for start in (0..input.frames.len()).step_by(period) {
        input.frames[start + period / 2] = [0.9; 2];
    }
    let shifted = shift_pitch(&input, 500);
    let offsets: Vec<_> = (0..input.frames.len())
        .step_by(period)
        .map(|start| {
            let peak = pulse_peak(&shifted.frames, start..start + period);
            peak.abs_diff(start + period / 2)
        })
        .collect();
    assert!(
        offsets.iter().all(|&offset| offset <= RATE as usize / 200),
        "click offsets in frames: {offsets:?}"
    );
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
