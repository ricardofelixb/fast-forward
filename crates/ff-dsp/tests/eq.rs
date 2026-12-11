//! Tone and live-update tests for the stereo insert equalizer.

use std::f64::consts::TAU;

use ff_dsp::eq::{BAND_COUNT, EqBand, EqBandKind, EqError, EqSettings, Equalizer, FLAT_BANDS};

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

#[expect(clippy::cast_possible_truncation, reason = "EQ input samples are f32")]
fn sine(frame: u32, rate: u32, hz: f64) -> f32 {
    (0.125 * (TAU * hz * f64::from(frame) / f64::from(rate)).sin()) as f32
}

fn response_db(rate: u32, settings: &EqSettings, hz: f64) -> f64 {
    let mut eq = Equalizer::new(settings);
    let window = rate / 5;
    let mut dry = 0.0;
    let mut wet = 0.0;
    for frame in 0..2 * window {
        let input = sine(frame, rate, hz);
        let [left, right] = eq.process([input, 0.0]);
        assert_eq!(right.abs().to_bits(), 0);
        if frame >= window {
            dry += f64::from(input).powi(2);
            wet += f64::from(left).powi(2);
        }
    }
    10.0 * (wet / dry).log10()
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() < tolerance,
        "{actual:.4} vs {expected:.4} dB"
    );
}

#[test]
fn plotted_response_matches_the_cascade() {
    use ff_dsp::eq::response_db;

    let rate = 48_000;
    for hz in [20.0, 1_000.0, 20_000.0] {
        near(response_db(&FLAT_BANDS, rate, hz), 0.0, f64::EPSILON);
    }
    let pass = EqBand {
        kind: EqBandKind::HighPass { slope_db: 24 },
        frequency_hz: 100.0,
        gain_db: 0.0,
    };
    let peak = EqBand {
        kind: EqBandKind::Peak { q: 1.0 },
        frequency_hz: 100.0,
        gain_db: 6.0,
    };
    near(response_db(&[pass], rate, 100.0), -3.0, 0.5);
    near(response_db(&[pass], rate, 50.0), -24.0, 1.0);
    near(response_db(&[peak], rate, 100.0), 6.0, 0.1);
    near(response_db(&[pass, peak], rate, 100.0), 3.0, 0.1);
}

#[test]
fn bands_shape_their_own_frequencies_at_each_render_rate() {
    let edited = [
        EqBand {
            kind: EqBandKind::LowShelf,
            frequency_hz: 160.0,
            gain_db: 8.0,
        },
        EqBand {
            kind: EqBandKind::Peak { q: 4.0 },
            frequency_hz: 1_000.0,
            gain_db: 12.0,
        },
        EqBand {
            kind: EqBandKind::Peak { q: 2.0 },
            frequency_hz: 2_500.0,
            gain_db: -6.0,
        },
        EqBand {
            kind: EqBandKind::HighShelf,
            frequency_hz: 6_000.0,
            gain_db: -9.0,
        },
    ];
    let mut bands = FLAT_BANDS;
    bands[..edited.len()].copy_from_slice(&edited);
    for rate in RATES {
        let combined = EqSettings::new(rate, bands).unwrap();
        let isolated = std::array::from_fn::<_, BAND_COUNT, _>(|i| {
            let mut settings = FLAT_BANDS;
            settings[i] = bands[i];
            EqSettings::new(rate, settings).unwrap()
        });
        for (i, (hz, wanted)) in [
            (40.0, 8.0),
            (1_000.0, 12.0),
            (2_500.0, -6.0),
            (16_000.0, -9.0),
        ]
        .into_iter()
        .enumerate()
        {
            let db =
                std::array::from_fn::<_, BAND_COUNT, _>(|i| response_db(rate, &isolated[i], hz));
            near(db[i], wanted, 0.25);
            near(
                response_db(rate, &combined, hz),
                db.into_iter().sum(),
                0.002,
            );
        }
        near(response_db(rate, &isolated[0], 160.0), 4.0, 0.002);
        near(response_db(rate, &isolated[3], 6_000.0), -4.5, 0.002);
        near(response_db(rate, &isolated[0], 6_000.0), 0.0, 0.01);
        near(response_db(rate, &isolated[3], 160.0), 0.0, 0.01);

        let mut wide = FLAT_BANDS;
        wide[1] = EqBand {
            kind: EqBandKind::Peak { q: 0.5 },
            ..bands[1]
        };
        let wide = EqSettings::new(rate, wide).unwrap();
        near(response_db(rate, &wide, 1_000.0), 12.0, 0.002);
        assert!(response_db(rate, &wide, 1_500.0) > response_db(rate, &isolated[1], 1_500.0) + 6.0);
    }
}

#[test]
fn pass_bands_have_butterworth_corners_and_the_selected_slope() {
    let rate = 48_000;
    for high in [true, false] {
        let (near_stop, far_stop, pass) = if high {
            (50.0, 25.0, 400.0)
        } else {
            (200.0, 400.0, 25.0)
        };
        for (slope_db, tolerance) in [(12, 1.5), (24, 2.0), (48, 3.0)] {
            let mut bands = FLAT_BANDS;
            bands[BAND_COUNT - 1] = EqBand {
                kind: if high {
                    EqBandKind::HighPass { slope_db }
                } else {
                    EqBandKind::LowPass { slope_db }
                },
                frequency_hz: 100.0,
                gain_db: 0.0,
            };
            let settings = EqSettings::new(rate, bands).unwrap();
            near(
                response_db(rate, &settings, near_stop),
                -f64::from(slope_db),
                tolerance,
            );
            near(response_db(rate, &settings, 100.0), -3.0, 0.5);
            near(response_db(rate, &settings, pass), 0.0, 0.5);
            if slope_db == 24 {
                near(response_db(rate, &settings, far_stop), -48.0, 3.0);
            }
        }
    }
}

#[test]
fn rejects_invalid_settings_even_for_a_neutral_band() {
    for rate in [0, 7_999, 384_001, u32::MAX] {
        assert_eq!(EqSettings::flat(rate).unwrap_err(), EqError::SampleRate);
    }
    for hz in [f64::NAN, f64::INFINITY, 19.99, 3_920.01, 4_000.0] {
        let mut bands = FLAT_BANDS;
        bands[0].frequency_hz = hz;
        assert_eq!(
            EqSettings::new(8_000, bands).unwrap_err(),
            EqError::Frequency(0)
        );
    }
    for gain in [f64::NAN, f64::NEG_INFINITY, -24.01, 24.01] {
        let mut bands = FLAT_BANDS;
        bands[2].gain_db = gain;
        assert_eq!(
            EqSettings::new(48_000, bands).unwrap_err(),
            EqError::Gain(2)
        );
    }
    for q in [f64::NAN, f64::INFINITY, 0.09, 12.01] {
        let mut bands = FLAT_BANDS;
        bands[1].kind = EqBandKind::Peak { q };
        assert_eq!(EqSettings::new(48_000, bands).unwrap_err(), EqError::Q(1));
    }
    let mut bands = FLAT_BANDS;
    bands[3].frequency_hz = 20_000.01;
    assert_eq!(
        EqSettings::new(96_000, bands).unwrap_err(),
        EqError::Frequency(3)
    );
}

#[test]
fn boundary_settings_keep_the_impulse_response_finite_and_decaying() {
    for (rate, high) in [(8_000, 3_920.0), (384_000, 20_000.0)] {
        let edited = [
            EqBand {
                kind: EqBandKind::LowShelf,
                frequency_hz: 20.0,
                gain_db: 24.0,
            },
            EqBand {
                kind: EqBandKind::Peak { q: 12.0 },
                frequency_hz: 20.0,
                gain_db: 24.0,
            },
            EqBand {
                kind: EqBandKind::Peak { q: 0.1 },
                frequency_hz: high,
                gain_db: 24.0,
            },
            EqBand {
                kind: EqBandKind::HighShelf,
                frequency_hz: high,
                gain_db: -24.0,
            },
        ];
        let mut bands = FLAT_BANDS.map(|mut band| {
            band.frequency_hz = band.frequency_hz.min(high);
            band
        });
        bands[..edited.len()].copy_from_slice(&edited);
        let mut eq = Equalizer::new(&EqSettings::new(rate, bands).unwrap());
        let out = eq.process([0.125, -0.25]);
        assert!(out.iter().all(|sample| sample.is_finite()));
        // A +24 dB, Q=12 peak at 20 Hz has a long but decaying tail.
        for i in 0..rate * 11 {
            let out = eq.process([0.0; 2]);
            assert!(out.iter().all(|sample| sample.abs() < 1.0));
            if i >= rate * 10 {
                assert!(
                    out.iter().all(|sample| sample.abs() < 1e-6),
                    "{rate} Hz at frame {i}: {out:?}"
                );
            }
        }
    }
}

#[test]
fn live_changes_fade_to_the_latest_curve_at_the_new_rate() {
    const HZ: f64 = 12_000.0;
    for (old_rate, rate) in RATES.into_iter().zip(RATES.into_iter().cycle().skip(1)) {
        let mut bands = FLAT_BANDS;
        bands[1] = EqBand {
            kind: EqBandKind::Peak { q: 6.0 },
            frequency_hz: HZ,
            gain_db: 12.0,
        };
        let old = EqSettings::new(old_rate, bands).unwrap();
        let mut eq = Equalizer::new(&old);
        let mut unchanged = Equalizer::new(&old);
        let mut frame = rate / 10;
        for i in 0..frame {
            let input = [0.0, sine(i, rate, HZ)];
            eq.process(input);
            unchanged.process(input);
        }

        bands[1] = EqBand {
            kind: EqBandKind::HighShelf,
            gain_db: 6.0,
            ..bands[1]
        };
        eq.set_settings(&EqSettings::new(rate, bands).unwrap());
        for i in 0..16 {
            if i == 4 {
                eq.set_settings(&EqSettings::flat(rate).unwrap());
            }
            let input = [0.0, sine(frame, rate, HZ)];
            let [left, right] = eq.process(input);
            assert_eq!(left.abs().to_bits(), 0);
            assert!((right - unchanged.process(input)[1]).abs() < 0.02);
            frame += 1;
        }

        bands[1] = EqBand {
            kind: EqBandKind::Peak { q: 6.0 },
            gain_db: -18.0,
            ..bands[1]
        };
        let latest = EqSettings::new(rate, bands).unwrap();
        let window = rate / 5;
        let mut dry = 0.0;
        let mut wet = 0.0;
        for i in 0..2 * window {
            if i < window {
                // Resending the same setting must not keep the fade from finishing.
                eq.set_settings(&latest);
            }
            let input = sine(frame + i, rate, HZ);
            let [left, right] = eq.process([0.0, input]);
            assert_eq!(left.abs().to_bits(), 0);
            assert!(right.abs() < 1.0, "live edit produced {right}");
            if i >= window {
                dry += f64::from(input).powi(2);
                wet += f64::from(right).powi(2);
            }
        }
        near(10.0 * (wet / dry).log10(), -18.0, 0.002);

        eq.set_settings(&EqSettings::flat(rate).unwrap());
        for i in 0..rate / 50 {
            eq.process([0.0, sine(frame + 2 * window + i, rate, HZ)]);
        }
        let input = [-0.0, -0.125];
        assert_eq!(eq.process(input).map(f32::to_bits), input.map(f32::to_bits));
    }
}

#[test]
fn swapping_reciprocal_bands_stays_flat_during_the_fade() {
    const RATE: u32 = 48_000;
    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::Peak { q: 1.0 },
        frequency_hz: 12_000.0,
        gain_db: 24.0,
    };
    bands[1] = EqBand {
        gain_db: -24.0,
        ..bands[0]
    };
    let mut eq = Equalizer::new(&EqSettings::new(RATE, bands).unwrap());
    for i in 0..RATE / 10 {
        eq.process([sine(i, RATE, 12_000.0), 0.0]);
    }
    bands.swap(0, 1);
    eq.set_settings(&EqSettings::new(RATE, bands).unwrap());
    let mut worst = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in 0..RATE / 100 {
        let input = sine(i, RATE, 12_000.0);
        let [output, _] = eq.process([input, 0.0]);
        let error = (output - input).abs();
        if error > worst.0 {
            worst = (error, input, output);
        }
    }
    let (error, input, output) = worst;
    assert!(
        error < 1e-6,
        "reciprocal EQs should cancel; got {output} for {input}"
    );
}

#[test]
fn small_bass_retune_preserves_the_sustained_note() {
    let mut bands = FLAT_BANDS;
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[1].frequency_hz = 50.01;
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit(&before, &after, 0.01);
}

#[test]
fn near_unity_shelf_edits_preserve_a_downstream_bass_peak() {
    for (before, after) in [(0.0, 0.001), (0.001, 0.0)] {
        let mut bands = FLAT_BANDS;
        bands[0].gain_db = before;
        bands[1] = EqBand {
            kind: EqBandKind::Peak { q: 12.0 },
            frequency_hz: 50.0,
            gain_db: 24.0,
        };
        let mut target = bands;
        target[0].gain_db = after;
        assert_sustained_bass_edit(
            &EqSettings::new(48_000, bands).unwrap(),
            &EqSettings::new(48_000, target).unwrap(),
            0.001,
        );
    }
}

#[test]
fn treble_shelf_edit_preserves_a_downstream_bass_peak() {
    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 16_000.0,
        gain_db: 0.0,
    };
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[0].gain_db = 3.0;
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit(&before, &after, 0.001);
}

#[test]
fn reciprocal_shelf_edit_preserves_the_bass_peak_between_them() {
    let mut bands = FLAT_BANDS;
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[0] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 16_000.0,
        gain_db: 3.0,
    };
    bands[2] = EqBand {
        gain_db: -3.0,
        ..bands[0]
    };
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit(&before, &after, 0.001);
}

#[test]
fn reciprocal_low_shelves_do_not_amplify_the_bass_peaks_history() {
    let mut bands = FLAT_BANDS;
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    for frequency_hz in [16_000.0, 50.0] {
        bands[0] = EqBand {
            kind: EqBandKind::LowShelf,
            frequency_hz,
            gain_db: -24.0,
        };
        bands[2] = EqBand {
            gain_db: 24.0,
            ..bands[0]
        };
        let after = EqSettings::new(48_000, bands).unwrap();
        assert_sustained_bass_edit(&before, &after, 0.01);
    }
}

#[test]
fn switching_nearly_inverse_shelves_preserves_the_bass_peak() {
    let mut enabled = bass_with_inverse_shelves();
    enabled[2].frequency_hz = 51.0;
    let mut bypassed = enabled;
    bypassed[0].gain_db = 0.0;
    bypassed[2].gain_db = 0.0;
    let enabled = EqSettings::new(48_000, enabled).unwrap();
    let bypassed = EqSettings::new(48_000, bypassed).unwrap();
    assert_sustained_bass_edit(&bypassed, &enabled, 0.07);
    assert_sustained_bass_edit(&enabled, &bypassed, 0.07);
}

fn outer_peak_edit(rate: u32) -> (EqSettings, EqSettings) {
    let mut bands = FLAT_BANDS;
    for (band, (frequency_hz, gain_db, q)) in
        bands
            .iter_mut()
            .zip([(50.0, -24.0, 12.0), (50.0, 24.0, 2.0), (51.0, 24.0, 12.0)])
    {
        *band = EqBand {
            kind: EqBandKind::Peak { q },
            frequency_hz,
            gain_db,
        };
    }
    let before = EqSettings::new(rate, bands).expect("fixture uses valid peaks");
    bands[0].gain_db = 0.0;
    bands[2].gain_db = 0.0;
    let after = EqSettings::new(rate, bands).expect("bypassed peaks remain valid");
    (before, after)
}

#[test]
fn bypassing_outer_peaks_does_not_amplify_an_off_center_tone() {
    const RATE: u32 = 48_000;
    let (before, after) = outer_peak_edit(RATE);
    let [mut edited, mut old, mut target] = [&before, &before, &after].map(Equalizer::new);
    let mut peaks = [0.0_f32; 3];
    for frame in 0..RATE * 2 + RATE / 20 {
        let input = [2.0 * sine(frame, RATE, 100.0), 0.0];
        if frame == RATE * 2 {
            edited.set_settings(&after);
        }
        let output = [&mut edited, &mut old, &mut target].map(|eq| eq.process(input)[0]);
        if frame >= RATE * 2 {
            peaks = std::array::from_fn(|i| peaks[i].max(output[i].abs()));
        }
    }
    let [actual, old, target] = peaks;
    assert!(
        actual <= old.max(target) + 0.02,
        "{actual} vs {old} and {target}"
    );
}

#[test]
fn mixed_stereo_replay_keeps_the_old_path_until_the_latest_edit_is_ready() {
    const RATE: u32 = 48_000;
    const FIRST_EDIT: u32 = 3 * RATE;
    const LAST_EDIT: u32 = FIRST_EDIT + 512;
    let (before, after) = outer_peak_edit(RATE);
    let mut other = FLAT_BANDS;
    other[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 20.0,
        gain_db: 24.0,
    };
    let intermediate = [20.0, 25.0].map(|frequency_hz| {
        other[1].frequency_hz = frequency_hz;
        EqSettings::new(RATE, other).unwrap()
    });
    let [mut edited, mut old, mut target] = [&before, &before, &after].map(Equalizer::new);
    for frame in 0..LAST_EDIT + RATE / 10 {
        if frame >= LAST_EDIT {
            edited.set_settings(&after);
        } else if frame >= FIRST_EDIT && frame % 32 == 0 {
            edited.set_settings(&intermediate[usize::from(frame % 64 == 0)]);
        }
        let input = [
            sine(frame, RATE, 50.0) + sine(frame, RATE, 100.0),
            sine(frame, RATE, 73.0) - sine(frame, RATE, 730.0),
        ];
        let [actual, from, to] = [&mut edited, &mut old, &mut target].map(|eq| eq.process(input));
        if frame < LAST_EDIT + RATE / 25 {
            assert_eq!(actual.map(f32::to_bits), from.map(f32::to_bits));
        } else {
            for ((actual, from), to) in actual.into_iter().zip(from).zip(to) {
                assert_between_references(actual, from, to, 2e-5);
                if frame >= LAST_EDIT + 3 * RATE / 50 {
                    assert!((actual - to).abs() < 2e-5, "{actual} vs settled {to}");
                }
            }
        }
    }
}

const EDIT_RATE: u32 = 48_000;
const EDIT_PRE_ROLL: u32 = 2 * EDIT_RATE;

fn peak_edit_settings(frequency_hz: f64, q: f64, gain_db: f64) -> EqSettings {
    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::Peak { q },
        frequency_hz,
        gain_db,
    };
    EqSettings::new(EDIT_RATE, bands).expect("edit fixtures use valid peak settings")
}

fn edit_input(frame: u32) -> [f32; 2] {
    [sine(frame, EDIT_RATE, 50.0), sine(frame, EDIT_RATE, 100.0)]
}

fn pre_rolled_eq(settings: &EqSettings) -> Equalizer {
    let mut eq = Equalizer::new(settings);
    for frame in 0..EDIT_PRE_ROLL {
        eq.process(edit_input(frame));
    }
    eq
}

#[test]
fn a_continuous_drag_becomes_audible_before_release() {
    let mut eq = pre_rolled_eq(&EqSettings::flat(EDIT_RATE).unwrap());
    let mut first_change = None;
    for frame in 0..2 * EDIT_RATE {
        // One edit every 16 ms. With Q12, replay takes longer than that.
        if frame % 768 == 0 {
            let gain = f64::from(frame / 768 + 1) / 10.0;
            eq.set_settings(&peak_edit_settings(50.0, 12.0, gain));
        }
        let input = edit_input(EDIT_PRE_ROLL + frame);
        if (eq.process(input)[0] - input[0]).abs() > 0.0005 {
            first_change.get_or_insert(frame);
        }
    }
    assert!(
        first_change.is_some_and(|frame| frame < EDIT_RATE / 4),
        "the drag must become audible within 250 ms; first change: {first_change:?}"
    );
}

#[test]
fn a_fast_edit_supersedes_a_slow_warmup_and_keeps_its_head_start() {
    let flat = EqSettings::flat(EDIT_RATE).unwrap();
    let [mut edited, mut fast_only] = [&flat; 2].map(pre_rolled_eq);
    let fast = peak_edit_settings(100.0, 1.0, 6.0);
    edited.set_settings(&peak_edit_settings(20.0, 12.0, 24.0));
    let mut heard_fast = false;
    for frame in 0..EDIT_RATE / 100 {
        if frame == 32 {
            edited.set_settings(&fast);
            fast_only.set_settings(&fast);
        }
        if frame == 96 {
            // From scratch, 110 Hz warms faster. It cannot beat the remaining
            // replay of the 100 Hz target after its 64-frame head start.
            edited.set_settings(&peak_edit_settings(110.0, 1.0, 6.0));
        }
        let input = edit_input(EDIT_PRE_ROLL + frame);
        let expected = fast_only.process(input);
        heard_fast |= (expected[1] - input[1]).abs() > 0.0005;
        let actual = edited.process(input);
        assert_eq!(
            actual.map(f32::to_bits),
            expected.map(f32::to_bits),
            "frame {frame}"
        );
    }
    assert!(heard_fast, "the fast target should be audible within 10 ms");
}

#[test]
fn releasing_an_edit_finishes_the_inflight_target_then_reaches_the_latest_curve() {
    let flat = EqSettings::flat(EDIT_RATE).unwrap();
    let final_settings = peak_edit_settings(50.0, 12.0, 18.0);
    let [mut edited, mut first_only, mut final_only] =
        [&flat, &flat, &final_settings].map(pre_rolled_eq);
    let first = peak_edit_settings(50.0, 12.0, 6.0);
    edited.set_settings(&first);
    first_only.set_settings(&first);
    let mut heard_first = false;
    for frame in 0..EDIT_RATE / 2 {
        if frame == 384 {
            edited.set_settings(&peak_edit_settings(50.0, 12.0, 12.0));
        } else if frame == 768 {
            edited.set_settings(&final_settings);
        }
        let input = edit_input(EDIT_PRE_ROLL + frame);
        let [actual, initial_target, final_target] =
            [&mut edited, &mut first_only, &mut final_only].map(|eq| eq.process(input));
        if frame < EDIT_RATE / 10 {
            heard_first |= (initial_target[0] - input[0]).abs() > 0.0005;
            assert_eq!(
                actual.map(f32::to_bits),
                initial_target.map(f32::to_bits),
                "frame {frame}"
            );
        }
        if frame >= EDIT_RATE * 9 / 20 {
            for (actual, expected) in actual.into_iter().zip(final_target) {
                assert!(
                    (actual - expected).abs() < 2e-5,
                    "{actual} vs released target {expected}"
                );
            }
        }
    }
    assert!(
        heard_first,
        "the first edit should remain audible after release"
    );
}

#[test]
fn a_short_history_keeps_the_old_path_audible_while_the_target_warms_on_live_input() {
    const RATE: u32 = 384_000;
    let (_, after) = outer_peak_edit(RATE);
    let mut edited = Equalizer::new(&EqSettings::flat(RATE).unwrap());
    let mut target = Equalizer::new(&after);
    for frame in 0..RATE * 3 / 2 {
        if frame == RATE {
            edited.set_settings(&after);
        }
        let input = [sine(frame, RATE, 50.0), sine(frame, RATE, 83.0)];
        let actual = edited.process(input);
        let to = target.process(input);
        if frame < RATE + RATE / 4 {
            assert_eq!(actual.map(f32::to_bits), input.map(f32::to_bits));
        } else {
            for ((actual, from), to) in actual.into_iter().zip(input).zip(to) {
                assert_between_references(actual, from, to, 2e-5);
                if frame >= RATE + 3 * RATE / 10 {
                    assert!((actual - to).abs() < 2e-5, "{actual} vs settled {to}");
                }
            }
        }
    }
}

fn assert_between_references(actual: f32, from: f32, to: f32, tolerance: f32) {
    assert!(
        (from.min(to) - tolerance..=from.max(to) + tolerance).contains(&actual),
        "{actual} outside crossfade endpoints {from} and {to}"
    );
}

#[test]
fn trimming_an_active_inverse_pair_preserves_the_sustained_note() {
    let bands = bass_with_inverse_shelves();
    let mut target = bands;
    target[2].gain_db = 23.9;
    assert_sustained_bass_edit(
        &EqSettings::new(48_000, bands).unwrap(),
        &EqSettings::new(48_000, target).unwrap(),
        0.02,
    );
}

#[test]
fn retuning_an_active_inverse_pair_preserves_the_sustained_note() {
    let bands = bass_with_inverse_shelves();
    let mut target = bands;
    target[2].frequency_hz = 50.01;
    assert_sustained_bass_edit(
        &EqSettings::new(48_000, bands).unwrap(),
        &EqSettings::new(48_000, target).unwrap(),
        0.01,
    );
}

fn bass_with_inverse_shelves() -> [EqBand; BAND_COUNT] {
    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 50.0,
        gain_db: -24.0,
    };
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    bands[2] = EqBand {
        gain_db: 24.0,
        ..bands[0]
    };
    bands
}

#[test]
fn retuning_a_bypassed_peak_does_not_affect_active_bands() {
    let mut bands = FLAT_BANDS;
    bands[2] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    bands[0] = EqBand {
        gain_db: 0.0,
        ..bands[2]
    };
    bands[1] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 16_000.0,
        gain_db: 3.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[0].frequency_hz = 50.01;
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit(&before, &after, 1e-7);
}

#[test]
fn enabling_a_shelf_after_bypassing_another_preserves_the_bass_peak() {
    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 16_000.0,
        gain_db: 3.0,
    };
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    bands[2] = bands[0];
    let mut eq = Equalizer::new(&EqSettings::new(48_000, bands).unwrap());
    bands[2].gain_db = 0.0;
    let before = EqSettings::new(48_000, bands).unwrap();
    eq.set_settings(&before);
    bands[3] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 3_000.0,
        gain_db: 0.001,
    };
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit_from(eq, &before, &after, 0.001);
}

#[test]
fn modest_peak_gain_edit_preserves_the_sustained_note() {
    let mut bands = FLAT_BANDS;
    bands[1] = EqBand {
        kind: EqBandKind::Peak { q: 12.0 },
        frequency_hz: 50.0,
        gain_db: 24.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[1].gain_db = 23.5;
    let after = EqSettings::new(48_000, bands).unwrap();
    // The requested cut changes the peak by about 0.044, not by 0.7.
    assert_sustained_bass_edit(&before, &after, 0.065);
}

#[test]
fn editing_a_pass_band_crossfades_to_the_warmed_four_section_response() {
    let mut bands = FLAT_BANDS;
    bands[7] = EqBand {
        kind: EqBandKind::HighPass { slope_db: 48 },
        frequency_hz: 50.0,
        gain_db: 0.0,
    };
    let before = EqSettings::new(48_000, bands).unwrap();
    bands[7].frequency_hz = 51.0;
    let after = EqSettings::new(48_000, bands).unwrap();
    assert_sustained_bass_edit(&before, &after, 0.01);
}

fn assert_sustained_bass_edit(before: &EqSettings, after: &EqSettings, limit: f32) {
    assert_sustained_bass_edit_from(Equalizer::new(before), before, after, limit);
}

fn assert_sustained_bass_edit_from(
    mut eq: Equalizer,
    before: &EqSettings,
    after: &EqSettings,
    limit: f32,
) {
    const RATE: u32 = 48_000;
    const WARMUP: u32 = RATE * 2;
    const END: u32 = WARMUP + RATE / 4;
    let mut unchanged = Equalizer::new(before);
    let mut target = Equalizer::new(after);
    for i in 0..END {
        let input = [0.4 * sine(i, RATE, 50.0), 0.0];
        if i == WARMUP {
            eq.set_settings(after);
        }
        let [actual, _] = eq.process(input);
        let [old, _] = unchanged.process(input);
        let [new, _] = target.process(input);
        if (WARMUP..WARMUP + RATE / 20).contains(&i) {
            let frame = i - WARMUP;
            assert!(
                (old - actual).abs() < limit,
                "got {actual} vs {old} at frame {frame}"
            );
        }
        if i >= WARMUP {
            assert_between_references(actual, old, new, 1e-5);
        }
        // Check the full target response after the transition has settled.
        if i >= END - RATE / 50 {
            assert!((new - actual).abs() < 1e-5, "got {actual} vs settled {new}");
        }
    }
}

#[test]
fn flat_eq_passes_stereo_samples_bit_for_bit() {
    for rate in [8_000, 44_100, 48_000, 96_000] {
        let settings = EqSettings::flat(rate).unwrap();
        if rate > 8_000 {
            assert_eq!(settings, EqSettings::new(rate, FLAT_BANDS).unwrap());
        }
        let mut eq = Equalizer::new(&settings);
        for input in [[1.5, -0.25], [0.125, 0.75], [-0.0_f32, 0.0], [0.0; 2]] {
            assert_eq!(eq.process(input).map(f32::to_bits), input.map(f32::to_bits));
        }
    }
}
