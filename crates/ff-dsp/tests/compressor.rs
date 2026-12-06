//! Transfer curve and detector behavior for the stereo track insert.

use ff_dsp::{Compressor, CompressorSettings, SAMPLE_RATE};

fn settings() -> CompressorSettings {
    CompressorSettings {
        threshold_db: -20.0,
        ratio: 4.0,
        attack_ms: 10.0,
        release_ms: 100.0,
        makeup_db: 0.0,
    }
}

fn assert_db(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-3,
        "{actual} dB, expected {expected} dB"
    );
}

fn gain_db(output: f32, input: f32) -> f64 {
    20.0 * (f64::from(output) / f64::from(input)).log10()
}

#[test]
fn applies_a_linked_hard_knee_and_reports_reduction_without_makeup() {
    let mut compressor = Compressor::new(settings(), SAMPLE_RATE);
    let quiet = [0.0625, -0.03125];
    assert_eq!(compressor.process(quiet, None), quiet);
    assert_db(compressor.reduction_db(), 0.0);

    for dry in [[0.125, -1.0], [1.0, -0.125]] {
        let mut out = dry;
        for _ in 0..SAMPLE_RATE / 2 {
            out = compressor.process(dry, None);
        }
        assert_db(gain_db(out[0], dry[0]), -15.0);
        assert_db(gain_db(out[1], dry[1]), -15.0);
        assert_db(compressor.reduction_db(), -15.0);
    }

    compressor.set_settings(CompressorSettings {
        makeup_db: 6.0,
        ..settings()
    });
    let out = compressor.process([1.0; 2], None);
    assert_db(gain_db(out[0], 1.0), -9.0);
    assert_db(compressor.reduction_db(), -15.0);
}

#[test]
fn external_detection_replaces_internal_detection_and_never_mixes_into_output() {
    let mut compressor = Compressor::new(settings(), SAMPLE_RATE);
    assert_eq!(compressor.process([1.0; 2], Some([0.0; 2])), [1.0; 2]);

    // The dry signal is too quiet to compress on its own. The key only hits right.
    let dry = [0.0625, -0.03125];
    let key = [0.0, -1.0];
    for _ in 0..SAMPLE_RATE / 2 {
        assert_eq!(compressor.process([0.0; 2], Some(key)), [0.0; 2]);
    }
    assert_db(compressor.reduction_db(), -15.0);
    let out = compressor.process(dry, Some(key));
    assert_db(gain_db(out[0], dry[0]), -15.0);
    assert_db(gain_db(out[1], dry[1]), -15.0);
}

#[test]
fn attack_and_release_follow_the_same_time_constants_at_each_sample_rate() {
    for rate in [44_100, 48_000, 96_000] {
        let mut compressor = Compressor::new(settings(), rate);
        let dry = [0.0625; 2];
        let remaining = (-1.0_f64).exp();
        let mut out = dry;
        for _ in 0..rate / 100 {
            out = compressor.process(dry, Some([1.0, 0.0]));
        }
        let attack_db = -15.0 * (1.0 - remaining);
        assert_db(compressor.reduction_db(), attack_db);
        assert_db(gain_db(out[0], dry[0]), attack_db);

        for _ in 0..rate / 2 {
            compressor.process(dry, Some([1.0, 0.0]));
        }
        for _ in 0..rate / 10 {
            out = compressor.process(dry, None);
        }
        let release_db = -15.0 * remaining;
        assert_db(compressor.reduction_db(), release_db);
        assert_db(gain_db(out[0], dry[0]), release_db);
    }
}

#[test]
fn bounds_settings_and_keeps_silence_and_extreme_inputs_finite() {
    let mut compressor = Compressor::new(
        CompressorSettings {
            threshold_db: -1000.0,
            ratio: f64::NAN,
            attack_ms: -1.0,
            release_ms: 1e6,
            makeup_db: f64::INFINITY,
        },
        0,
    );
    let effective = compressor.settings();
    assert_eq!(
        effective.threshold_db.to_bits(),
        CompressorSettings::THRESHOLD_DB.start().to_bits()
    );
    assert_eq!(
        effective.ratio.to_bits(),
        CompressorSettings::default().ratio.to_bits()
    );
    assert_eq!(
        effective.attack_ms.to_bits(),
        CompressorSettings::ATTACK_MS.start().to_bits()
    );
    assert_eq!(
        effective.release_ms.to_bits(),
        CompressorSettings::RELEASE_MS.end().to_bits()
    );
    assert_eq!(
        effective.makeup_db.to_bits(),
        CompressorSettings::default().makeup_db.to_bits()
    );

    // A bad sample must not hide its valid stereo partner or poison the envelope.
    let out = compressor.process([f32::NAN, -0.25], Some([f32::INFINITY, -1.0]));
    assert_eq!(out[0].to_bits(), 0.0_f32.to_bits());
    assert!(out[1] > -0.25 && out[1] < 0.0);
    assert!(compressor.reduction_db() < 0.0);
    for _ in 0..SAMPLE_RATE {
        assert_eq!(compressor.process([0.0; 2], None), [0.0; 2]);
        assert!(compressor.reduction_db().is_finite());
    }

    compressor.set_settings(CompressorSettings {
        ratio: 1.0,
        makeup_db: *CompressorSettings::MAKEUP_DB.end(),
        ..settings()
    });
    for _ in 0..SAMPLE_RATE * 3 {
        compressor.process([1.0; 2], None);
    }
    assert_db(compressor.reduction_db(), 0.0);
    let out = compressor.process([f32::MAX, -f32::MAX], None);
    assert_eq!(out, [f32::MAX, -f32::MAX]);
}
