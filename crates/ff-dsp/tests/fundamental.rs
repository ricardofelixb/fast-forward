//! Offline pitch measurement across stable and unvoiced sounds.
#![forbid(unsafe_code)]

use ff_dsp::estimate_fundamental;

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fixtures generate short positive durations and f32 PCM"
)]
fn tone(rate: u32, hz: f64, seconds: f64, envelope: impl Fn(f64) -> f64) -> Vec<[f32; 2]> {
    (0..(f64::from(rate) * seconds) as usize)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            [(envelope(t) * (std::f64::consts::TAU * hz * t).sin()) as f32; 2]
        })
        .collect()
}

fn close(samples: &[[f32; 2]], rate: u32, hz: f64, tolerance: f64) {
    let pitch = estimate_fundamental(samples, rate).expect("a stable pitch");
    let cents: f64 = 1200.0 * (pitch.hz / hz).log2();
    assert!(
        cents.abs() <= tolerance,
        "{} Hz, {cents:+.2} cents",
        pitch.hz
    );
    assert!((0.75..=1.0).contains(&pitch.confidence), "{pitch:?}");
}

#[test]
fn measures_a_kick_tail_after_leading_silence_and_a_loud_attack() {
    let rate = 44_100;
    let mut kick = vec![[0.0; 2]; rate as usize * 3];
    kick.extend(tone(rate, 390.0, 0.02, |_| 0.95));
    kick.extend(tone(rate, 55.0, 0.55, |t| 0.45 * (-8.0 * t).exp()));
    close(&kick, rate, 55.0, 10.0);
}

#[test]
fn measures_a_note_after_a_quiet_hiss_lead_in() {
    let mut seed = 1;
    let mut samples: Vec<_> = (0..120_000)
        .map(|_| {
            // About -70 dBFS RMS, with occasional peaks above -60 dBFS.
            let hiss = (0..4).map(|_| noise_sample(&mut seed)).sum::<f32>() * 0.00055;
            [hiss; 2]
        })
        .collect();
    samples.extend(tone(48_000, 55.0, 1.0, |_| 0.5));
    close(&samples, 48_000, 55.0, 5.0);
}

#[test]
fn measures_low_high_and_detuned_notes() {
    let detuned = 110.0 * 2.0_f64.powf(24.0 / 1200.0);
    for hz in [27.5, 32.703, detuned, 1046.502] {
        close(&tone(48_000, hz, 0.4, |_| 0.5), 48_000, hz, 5.0);
    }
}

#[test]
fn prefers_the_longer_run_over_a_louder_periodic_hit() {
    let mut samples = tone(48_000, 220.0, 0.21, |_| 0.8);
    samples.extend(tone(48_000, 55.0, 0.42, |_| 0.15));
    close(&samples, 48_000, 55.0, 10.0);
}

fn noise_sample(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *seed as f32 / u32::MAX as f32 - 0.5
}

#[test]
fn rejects_nonperiodic_and_short_sounds() {
    let mut seed = 1;
    let noise: Vec<_> = (0..24_000)
        .map(|_| [0.5 * noise_sample(&mut seed); 2])
        .collect();
    let mut short = tone(48_000, 220.0, 0.05, |_| 0.7);
    short.resize(24_000, [0.0; 2]);
    let mut click = vec![[0.0; 2]; 24_000];
    click[0] = [1.0; 2];
    for samples in [noise, short, click, vec![[0.0; 2]; 24_000]] {
        assert_eq!(estimate_fundamental(&samples, 48_000), None);
    }
}
