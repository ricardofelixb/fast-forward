//! Exercises phrase detection on synthetic mono input.

use ff_dsp::speech_onset::SpeechOnset;

fn run(rate: u32, signal: impl Fn(f32) -> f32) -> (Vec<f64>, [u64; 2]) {
    let mut detector = SpeechOnset::new(rate);
    let mut seed = 42_u32;
    let onsets = (0..rate * 5)
        .filter_map(|frame| {
            let time = frame as f32 / rate as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f32::from((seed >> 16) as u16) / 32768.0 - 1.0;
            let speech = 0.65 + 0.35 * (time * std::f32::consts::TAU * 4.0).cos();
            detector
                .push(noise * (0.0001 + speech * signal(time)))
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
fn rearms_for_ten_phrases_through_dips_and_nonstationary_noise() {
    let onsets = [
        0.53, 2.49, 4.57, 6.46, 8.55, 10.51, 12.44, 14.59, 16.48, 18.53,
    ];
    for rate in [44_100, 48_000] {
        let mut detector = SpeechOnset::new(rate);
        let mut seed = 827_u32;
        let mut found = Vec::new();
        for frame in 0..rate * 20 {
            let time = frame as f32 / rate as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f32::from((seed >> 16) as u16) / 32768.0 - 1.0;
            let phase = (time + 0.4) % 2.0;
            let ambient = if (0.5..0.54).contains(&phase) || (1.32..1.38).contains(&phase) {
                0.000_001
            } else {
                0.0009 + 0.00065 * (time * 17.0).sin()
            };
            let speech = onsets.iter().find_map(|&onset| {
                let phrase = time - onset;
                (0.0..0.37)
                    .contains(&phrase)
                    .then(|| 0.12 * (0.6 + 0.4 * (phrase * std::f32::consts::TAU * 4.0).cos()))
            });
            if let Some(hit) = detector.push(noise * (ambient + speech.unwrap_or_default())) {
                detector.resolve(hit, false);
                found.push(hit.frame as f64 / f64::from(rate));
            }
        }
        assert_eq!(
            found.len(),
            10,
            "{rate}: {found:?}, {:?}",
            detector.rejected()
        );
        for (actual, expected) in found.into_iter().zip(onsets) {
            assert!(
                (actual - f64::from(expected)).abs() <= 0.01,
                "{actual} vs {expected}"
            );
        }
    }
}

#[test]
fn detector_gain_finds_ten_quiet_phrases_over_room_noise() {
    let starts = [
        0.530, 2.492, 4.576, 6.463, 8.559, 10.514, 12.446, 14.599, 16.481, 18.531,
    ];
    for rate in [44_100, 48_000] {
        let mut boosted = SpeechOnset::new(rate).with_gain_db(20.0);
        boosted.reset();
        let mut default = SpeechOnset::new(rate);
        let mut seed = 827_u32;
        let mut found = Vec::new();
        let mut peak = 0.0_f32;
        for frame in 0..rate * 20 {
            let time = frame as f32 / rate as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f32::from((seed >> 16) as u16) / 32768.0 - 1.0;
            let phase = time % 2.0;
            let room = if (0.31..0.35).contains(&phase) {
                0.000_001
            } else {
                0.000_12 + 0.000_06 * (time * 17.0).sin()
            };
            let syllables = starts.iter().find_map(|&start| {
                let age = time - start;
                (0.0..0.40).contains(&age).then(|| {
                    let shape = 0.25 + 0.75 * (age * std::f32::consts::PI * 4.0).cos().powi(2);
                    let voice = (age * std::f32::consts::TAU * 660.0).sin() * 0.60
                        + (age * std::f32::consts::TAU * 1320.0).sin() * 0.25
                        + noise * 0.15;
                    0.0028 * (age / 0.006).min(1.0) * shape * voice
                })
            });
            let rumble = 0.000_65 * (time * std::f32::consts::TAU * 60.0).sin();
            let sample = rumble + noise * room + syllables.unwrap_or_default();
            peak = peak.max(sample.abs());
            assert!(default.push(sample).is_none());
            if let Some(hit) = boosted.push(sample) {
                // Gain changes the detector gate, not the reported device level.
                assert!(hit.level_dbfs < -55.0, "{hit:?}");
                boosted.resolve(hit, false);
                found.push(hit.frame as f64 / f64::from(rate));
            }
        }
        let peak_dbfs = 20.0 * peak.log10();
        assert!((-54.0..=-48.0).contains(&peak_dbfs), "{peak_dbfs} dBFS");
        assert!(
            default.rejected().quiet >= 10,
            "{rate}: {:?}",
            default.rejected()
        );
        assert_eq!(
            found.len(),
            starts.len(),
            "{rate}: {found:?}, {:?}",
            boosted.rejected()
        );
        for (actual, start) in found.into_iter().zip(starts) {
            assert!(
                (actual - f64::from(start)).abs() <= 0.01,
                "{rate}: {actual} vs {start}"
            );
        }
    }
}

#[test]
fn ignored_rise_during_refractory_does_not_disarm_a_quiet_detector() {
    for rate in [44_100, 48_000] {
        let (onsets, _) = run(rate, |t| {
            if [(0.50..0.75), (1.92..1.95), (2.04..2.34)]
                .iter()
                .any(|range| range.contains(&t))
            {
                0.2
            } else {
                0.0
            }
        });
        assert_eq!(onsets.len(), 2, "{rate}: {onsets:?}");
        assert!((onsets[1] - 2.04).abs() <= 0.01);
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
            run(rate, |t| 0.005 * 10.0_f32.powf(t / 8.0)).0.is_empty(),
            "{rate}"
        );
    }
}
