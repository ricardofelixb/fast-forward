//! Exercises phrase detection on synthetic mono input.

use ff_dsp::speech_onset::SpeechOnset;

fn run(rate: u32, signal: impl Fn(f64) -> f32) -> (Vec<f64>, [u64; 2]) {
    let mut detector = SpeechOnset::new(rate);
    let mut seed = 42_u32;
    let onsets = (0..rate * 5)
        .filter_map(|frame| {
            let time = f64::from(frame) / f64::from(rate);
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f32::from((seed >> 16) as u16) / 32768.0 - 1.0;
            let speech = 0.65 + 0.35 * (time * std::f64::consts::TAU * 4.0).cos();
            detector
                .push(noise * (0.0001 + speech as f32 * signal(time)))
                .map(|onset| {
                    detector.resolve(onset, false);
                    onset.frame as f64 / f64::from(rate)
                })
        })
        .collect();
    let counts = detector.rejected();
    (onsets, [counts.short, counts.quiet])
}

#[test]
fn marks_phrases_and_refines_onsets_at_both_rates() {
    for rate in [44_100, 48_000] {
        let (onsets, counts) = run(rate, |t| {
            if [(0.537, 0.737), (0.837, 1.037), (3.137, 3.537)]
                .into_iter()
                .any(|(from, to)| (from..to).contains(&t))
            {
                0.15
            } else {
                0.0
            }
        });
        assert_eq!(onsets.len(), 2, "{rate}: {onsets:?}, {counts:?}");
        for (actual, expected) in onsets.into_iter().zip([0.537, 3.137]) {
            assert!(
                (actual - expected).abs() <= 0.01,
                "{rate}: {actual} vs {expected}"
            );
        }
    }
}

#[test]
fn rejects_clicks_quiet_speech_steady_noise_and_slow_fades() {
    for rate in [44_100, 48_000] {
        let (onsets, counts) = run(rate, |t| {
            if (0.503..0.508).contains(&t) {
                0.5
            } else if (2.0..2.4).contains(&t) {
                0.001
            } else {
                0.0
            }
        });
        assert!(onsets.is_empty(), "{rate}: {onsets:?}");
        assert_eq!(counts, [1, 1], "{rate}");
        assert!(run(rate, |_| 0.0).0.is_empty(), "{rate}");
        assert!(
            run(rate, |t| 0.005 * 10.0_f32.powf(t as f32 / 8.0))
                .0
                .is_empty(),
            "{rate}"
        );
    }
}
