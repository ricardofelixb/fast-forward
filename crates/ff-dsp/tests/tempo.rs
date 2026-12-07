//! Tempo and transient estimation from synthesized audio.
#![forbid(unsafe_code)]

use ff_dsp::estimate_tempo;

fn clicks(rate: u32, bpm: f64) -> Vec<[f32; 2]> {
    click_section(rate, bpm, 30 * rate, 0.25)
}

fn click_section(rate: u32, bpm: f64, frames: u32, lead_in: f64) -> Vec<[f32; 2]> {
    let period = 60.0 / bpm;
    (0..frames)
        .map(|frame| {
            let time = f64::from(frame) / f64::from(rate) - lead_in;
            if time < 0.0 {
                return [0.0; 2];
            }
            let phase = time % period;
            let kick = burst(phase, 0.035, 90.0);
            let hat = 0.18 * burst(phase - period / 2.0, 0.012, 3400.0);
            [kick + hat, kick + 0.5 * hat]
        })
        .collect()
}

#[expect(clippy::cast_possible_truncation, reason = "synthesize f32 PCM")]
fn burst(time: f64, length: f64, hz: f64) -> f32 {
    if (0.0..length).contains(&time) {
        ((std::f64::consts::TAU * hz * time).sin() * (1.0 - time / length).powi(3)) as f32
    } else {
        0.0
    }
}

#[test]
fn tempo_estimate_finds_kick_and_hat_pulse_at_native_rates() {
    for rate in [44_100, 48_000] {
        for bpm in [
            60.0, 90.0, 110.0, 124.5, 140.0, 180.0, 185.0, 190.0, 195.0, 198.0, 200.0,
        ] {
            let estimate = estimate_tempo(&clicks(rate, bpm), rate, None);
            assert!(
                estimate.bpm.is_some_and(|value| {
                    (value - bpm).abs() <= 0.1 + 1e-9
                        // For nearly tied octaves, prefer the common range.
                        || ([195.0, 200.0].contains(&bpm) && (value - bpm / 2.0).abs() <= 0.1 + 1e-9)
                }),
                "{bpm} BPM at {rate} Hz: {estimate:?}"
            );
            assert!((estimate.first_onset_s.unwrap() - 0.25).abs() <= 0.01);
            assert!(estimate.confidence.unwrap() > 0.5, "{estimate:?}");
        }
    }
}

#[test]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the positive, short duration fits in u32 frames"
)]
fn tempo_estimate_finds_the_pulse_in_short_loops() {
    for rate in [44_100, 48_000] {
        // A single bar has few observations on the 10 ms hop grid. Check
        // that it finds the right pulse; require more precision over two bars.
        for (beats, tolerance) in [(4.0, 1.0), (8.0, 0.1)] {
            for bpm in [90.0, 100.0, 120.0, 124.5, 128.0, 140.0] {
                let frames = (beats * 60.0 * f64::from(rate) / bpm).round() as u32;
                let estimate = estimate_tempo(&click_section(rate, bpm, frames, 0.0), rate, None);
                assert!(
                    estimate
                        .bpm
                        .is_some_and(|value| (value - bpm).abs() <= tolerance + 1e-9),
                    "{beats} beats at {bpm} BPM and {rate} Hz: {estimate:?}"
                );
            }
        }
    }
}

#[test]
fn tempo_estimate_prefers_the_common_octave_over_a_close_half_tempo() {
    for rate in [44_100, 48_000] {
        for (bpm, seconds, lead_in) in [(124.0, 30, 0.25), (128.0, 10, 0.1), (142.0, 30, 0.25)] {
            let frames = click_section(rate, bpm, seconds * rate, lead_in);
            let estimate = estimate_tempo(&frames, rate, None);
            assert_eq!(
                estimate.bpm,
                Some(bpm),
                "{bpm} BPM at {rate} Hz: {estimate:?}"
            );
        }
    }
}

#[test]
fn tempo_estimate_near_selects_the_matching_octave() {
    let frames = clicks(48_000, 70.0);
    for expected in [70.0, 140.0] {
        let estimate = estimate_tempo(&frames, 48_000, Some(expected));
        assert!(
            (estimate.bpm.unwrap() - expected).abs() <= 0.1 + 1e-9,
            "near {expected}: {estimate:?}"
        );
    }
}

#[test]
fn tempo_estimate_rejects_a_held_bass_note() {
    let rate = 44_100_u32;
    let sine: Vec<_> = (0..60 * rate)
        .map(|frame| {
            let cycles = (frame % rate) as f32 * 31.0 / rate as f32;
            [(std::f32::consts::TAU * cycles).sin(); 2]
        })
        .collect();
    let estimate = estimate_tempo(&sine, rate, None);
    assert!(estimate.bpm.is_none(), "{estimate:?}");
    assert!(estimate.confidence.is_none());
}

#[test]
fn tempo_estimate_rejects_silence_held_tone_and_noise() {
    let rate = 44_100_u32;
    let silence = vec![[0.0; 2]; 10 * rate as usize];
    assert!(estimate_tempo(&silence, rate, None).first_onset_s.is_none());
    let sine: Vec<_> = (0..10 * rate)
        .map(|frame| [burst(f64::from(frame) / f64::from(rate), 1000.0, 440.0); 2])
        .collect();
    let mut state = 42_u32;
    let noise: Vec<_> = (0..10 * rate)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [f32::from(u16::try_from(state >> 16).expect("upper 16 bits")) / 32_768.0 - 1.0; 2]
        })
        .collect();
    for frames in [silence, sine, noise] {
        let estimate = estimate_tempo(&frames, rate, None);
        assert!(estimate.bpm.is_none(), "{estimate:?}");
        assert!(estimate.confidence.is_none());
    }
}
