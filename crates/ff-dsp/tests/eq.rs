//! Tone and live-update tests for the stereo insert equalizer.

use std::f64::consts::TAU;

use ff_dsp::eq::{EqBand, EqBandKind, EqSettings, Equalizer, FLAT_BANDS};

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

#[expect(clippy::cast_possible_truncation, reason = "EQ input samples are f32")]
fn sine(frame: u32, rate: u32, hz: f64) -> f32 {
    (0.125 * (TAU * hz * f64::from(frame) / f64::from(rate)).sin()) as f32
}

fn response_db(rate: u32, settings: EqSettings, hz: f64) -> f64 {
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
fn bands_shape_their_own_frequencies_at_each_render_rate() {
    let bands = [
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
    for rate in RATES {
        let combined = EqSettings::new(rate, bands).unwrap();
        let isolated = std::array::from_fn::<_, 4, _>(|i| {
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
            let db = isolated.map(|settings| response_db(rate, settings, hz));
            near(db[i], wanted, 0.25);
            near(response_db(rate, combined, hz), db.into_iter().sum(), 0.002);
        }
        near(response_db(rate, isolated[0], 160.0), 4.0, 0.002);
        near(response_db(rate, isolated[3], 6_000.0), -4.5, 0.002);
        near(response_db(rate, isolated[0], 6_000.0), 0.0, 0.01);
        near(response_db(rate, isolated[3], 160.0), 0.0, 0.01);

        let mut wide = FLAT_BANDS;
        wide[1] = EqBand {
            kind: EqBandKind::Peak { q: 0.5 },
            ..bands[1]
        };
        let wide = EqSettings::new(rate, wide).unwrap();
        near(response_db(rate, wide, 1_000.0), 12.0, 0.002);
        assert!(response_db(rate, wide, 1_500.0) > response_db(rate, isolated[1], 1_500.0) + 6.0);
    }
}

#[test]
fn flat_eq_passes_stereo_samples_bit_for_bit() {
    for rate in RATES {
        for settings in [
            EqSettings::flat(rate).unwrap(),
            EqSettings::new(rate, FLAT_BANDS).unwrap(),
        ] {
            let mut eq = Equalizer::new(settings);
            for input in [[1.5, -0.25], [0.125, 0.75], [-0.0_f32, 0.0], [0.0; 2]] {
                assert_eq!(eq.process(input).map(f32::to_bits), input.map(f32::to_bits));
            }
        }
    }
}
