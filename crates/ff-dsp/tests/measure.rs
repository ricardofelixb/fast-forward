//! Measurements of generated signals with known levels and frequency content.

use std::f64::consts::TAU;

use ff_dsp::{SAMPLE_RATE, measure};

#[expect(clippy::cast_possible_truncation, reason = "rendered samples are f32")]
fn sine(hz: f64, amplitude: f64, frames: u32) -> Vec<f32> {
    (0..frames)
        .flat_map(|frame| {
            let phase = f64::from(frame) * TAU * hz / f64::from(SAMPLE_RATE);
            [(amplitude * phase.sin()) as f32; 2]
        })
        .collect()
}

fn near(value: Option<f64>, expected: f64, tolerance: f64) {
    let value = value.expect("a level was measured");
    assert!(
        (value - expected).abs() <= tolerance,
        "expected {expected} ± {tolerance}, got {value}"
    );
}

#[test]
fn sine_has_known_peak_rms_and_centroid() {
    let level = measure(&sine(1_000.0, 0.5, SAMPLE_RATE), SAMPLE_RATE);
    near(Some(level.duration_s), 1.0, 1e-12);
    near(level.peak_dbfs, -6.02, 0.05);
    near(level.rms_dbfs, -9.03, 0.05);
    near(level.centroid_hz, 1_000.0, 20.0);
    assert!(!level.silent);
    assert_eq!(level.clipped_samples, 0);
}

#[test]
fn side_to_mid_distinguishes_mono_from_panned_audio() {
    assert_eq!(measure(&[0.5, 0.5], SAMPLE_RATE).side_to_mid_db, None);
    assert_eq!(measure(&[0.5, -0.5], SAMPLE_RATE).side_to_mid_db, None);
    for samples in [[0.0, 0.5], [0.5, 0.0]] {
        near(measure(&samples, SAMPLE_RATE).side_to_mid_db, 0.0, 1e-12);
    }
    near(
        measure(&[0.75, 0.25], SAMPLE_RATE).side_to_mid_db,
        -6.02,
        0.01,
    );
}

#[test]
fn each_tone_has_the_most_relative_rms_in_its_own_band() {
    for (index, hz) in [50.0, 250.0, 1_000.0, 8_000.0].into_iter().enumerate() {
        let mut tone = sine(hz, 0.5, SAMPLE_RATE);
        for [left, right] in tone.as_chunks_mut::<2>().0 {
            *right = -*left;
        }
        let level = measure(&tone, SAMPLE_RATE);
        let bands = [level.low_db, level.low_mid_db, level.mid_db, level.high_db];
        near(bands[index], 0.0, 0.5);
        for (other, band) in bands.into_iter().enumerate() {
            if other != index {
                assert!(band.unwrap() < -10.0, "{hz} Hz: {bands:?}");
            }
        }
    }
}

#[test]
fn loudness_matches_the_ebu_stereo_reference_and_needs_400_ms() {
    let amplitude = 10.0_f64.powf(-23.0 / 20.0);
    let tone = sine(1_000.0, amplitude, SAMPLE_RATE);
    near(measure(&tone, SAMPLE_RATE).lufs, -23.0, 0.1);
    let boundary = SAMPLE_RATE as usize * 4 / 10 * 2;
    near(measure(&tone[..boundary], SAMPLE_RATE).lufs, -23.0, 0.1);
    assert!(measure(&tone[..boundary - 2], SAMPLE_RATE).lufs.is_none());
}

#[test]
fn true_peak_detects_inter_sample_overs_and_plr_uses_loudness() {
    // A quarter-rate sine sampled 45 degrees from its peaks, on the right only.
    let waveform = [0.0, 0.63, 0.0, 0.63, 0.0, -0.63, 0.0, -0.63];
    let tone = waveform.repeat(SAMPLE_RATE as usize / 4);
    let level = measure(&tone, SAMPLE_RATE);
    let true_peak = level.true_peak_dbtp.unwrap();
    assert!(true_peak > level.peak_dbfs.unwrap() + 2.0);
    near(level.plr_db, true_peak - level.lufs.unwrap(), 1e-12);
    assert_eq!(level.clipped_samples, 0);

    let short = measure(&waveform, SAMPLE_RATE);
    assert!(short.true_peak_dbtp.unwrap() > short.peak_dbfs.unwrap());
    near(Some(short.duration_s), 4.0 / f64::from(SAMPLE_RATE), 1e-12);
    assert!(short.lufs.is_none());
    assert!(short.plr_db.is_none());
    let unsupported_rate = measure(&waveform, 15);
    assert!(!unsupported_rate.silent);
    assert!(unsupported_rate.true_peak_dbtp.is_none());
    assert!(unsupported_rate.plr_db.is_none());
    let silence = measure(&[0.0; 8], SAMPLE_RATE);
    assert!(silence.true_peak_dbtp.is_none());
    assert!(silence.plr_db.is_none());
}

#[test]
fn stereo_correlation_and_bass_mono_loss_distinguish_stereo_signals() {
    let mut tone = sine(60.0, 0.25, SAMPLE_RATE);
    let in_phase = measure(&tone, SAMPLE_RATE);
    near(in_phase.phase_correlation, 1.0, 1e-12);
    near(in_phase.low_phase_correlation, 1.0, 1e-12);
    near(in_phase.low_mono_loss_db, 0.0, 1e-12);

    for [left, right] in tone.as_chunks_mut::<2>().0 {
        *right = -*left;
    }
    let inverted = measure(&tone, SAMPLE_RATE);
    near(inverted.phase_correlation, -1.0, 1e-12);
    near(inverted.low_phase_correlation, -1.0, 1e-12);
    near(inverted.low_mono_loss_db, -120.0, 1e-12);

    // A louder, centred mid overwhelms the full-band correlation, not the bass meter.
    for (sample, mid) in tone.iter_mut().zip(sine(2_000.0, 0.75, SAMPLE_RATE)) {
        *sample += mid;
    }
    let mixed = measure(&tone, SAMPLE_RATE);
    near(mixed.phase_correlation, 0.8, 1e-6);
    assert!(mixed.low_phase_correlation.unwrap() < -0.99);
    assert!(mixed.low_mono_loss_db.unwrap() < -30.0);

    let mut one_side = sine(60.0, 0.5, SAMPLE_RATE);
    for [_, right] in one_side.as_chunks_mut::<2>().0 {
        *right = 0.0;
    }
    let one_side = measure(&one_side, SAMPLE_RATE);
    assert!(one_side.phase_correlation.is_none());
    assert!(one_side.low_phase_correlation.is_none());
    near(one_side.low_mono_loss_db, -3.0103, 0.0001);

    let silence = measure(&[0.0; 8], SAMPLE_RATE);
    assert!(silence.phase_correlation.is_none());
    assert!(silence.low_phase_correlation.is_none());
    assert!(silence.low_mono_loss_db.is_none());
}

#[test]
fn pearson_correlation_ignores_channel_means() {
    // Orthogonal zero-mean patterns with different DC offsets.
    let frames = [0.75, 0.125, 0.75, -0.375, 0.25, 0.125, 0.25, -0.375];
    near(measure(&frames, SAMPLE_RATE).phase_correlation, 0.0, 1e-12);
    assert!(measure(&[0.5; 8], SAMPLE_RATE).phase_correlation.is_none());
}

#[test]
fn small_speaker_reports_mono_survival_and_relative_band_energy() {
    for (index, hz) in [220.0, 500.0, 1_400.0, 3_500.0].into_iter().enumerate() {
        let level = measure(&sine(hz, 0.5, SAMPLE_RATE), SAMPLE_RATE);
        let speaker = level.small_speaker.unwrap();
        let bands = [
            speaker.upper_bass_db,
            speaker.low_mid_db,
            speaker.mid_db,
            speaker.presence_db,
        ];
        near(Some(speaker.survival_db), 0.0, 0.5);
        near(bands[index], 0.0, 0.5);
        for (other, band) in bands.into_iter().enumerate() {
            if index != other {
                assert!(band.unwrap() < -8.0, "{hz} Hz: {bands:?}");
            }
        }
    }
    // Give the high-pass startup transient little weight in the sub-bass RMS.
    let sub = measure(&sine(50.0, 0.5, 4 * SAMPLE_RATE), SAMPLE_RATE);
    near(
        sub.small_speaker.map(|speaker| speaker.survival_db),
        -38.17,
        0.5,
    );
    let treble = measure(&sine(10_000.0, 0.5, SAMPLE_RATE), SAMPLE_RATE);
    assert!(treble.small_speaker.unwrap().survival_db < -24.0);

    let mut tone = sine(500.0, 0.5, SAMPLE_RATE);
    for [left, right] in tone.as_chunks_mut::<2>().0 {
        *right = -*left;
    }
    assert!(measure(&tone, SAMPLE_RATE).small_speaker.is_none());
    assert!(measure(&[0.0; 8], SAMPLE_RATE).small_speaker.is_none());
}

#[test]
fn small_speaker_omits_bands_above_nyquist_but_measures_one_sided_input() {
    // At 1 kHz, this right-only tone is 250 Hz and the speaker low-pass is out of range.
    let tone = [0.0, 0.5, 0.0, 0.0, 0.0, -0.5, 0.0, 0.0].repeat(250);
    let speaker = measure(&tone, 1_000).small_speaker.unwrap();
    near(Some(speaker.survival_db), -3.03, 0.05);
    near(speaker.upper_bass_db, -0.32, 0.1);
    assert!(speaker.low_mid_db.is_some());
    assert!(speaker.mid_db.is_none());
    assert!(speaker.presence_db.is_none());
    assert!(measure(&tone, 300).small_speaker.is_none());
}

#[test]
fn white_noise_is_brighter_than_a_low_sine() {
    let mut seed = 41_u32;
    let noise: Vec<_> = (0..SAMPLE_RATE * 2)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed as f32 / 2.0_f32.powi(31) - 1.0
        })
        .collect();
    assert!(measure(&noise, SAMPLE_RATE).centroid_hz.unwrap() > 8_000.0);
    let bass = sine(100.0, 0.5, SAMPLE_RATE);
    assert!(measure(&bass, SAMPLE_RATE).centroid_hz.unwrap() < 150.0);
}

#[test]
fn centroid_ignores_quiet_windows_without_cancelling_opposite_channels() {
    let mut signal = sine(100.0, 0.5, 4_096);
    for [left, right] in signal.as_chunks_mut::<2>().0 {
        *right = -*left;
    }
    signal.extend(sine(10_000.0, 0.0005, 4_096));
    assert!(measure(&signal, SAMPLE_RATE).centroid_hz.unwrap() < 150.0);
    let quiet = measure(&sine(1_000.0, 0.0005, SAMPLE_RATE), SAMPLE_RATE);
    assert!(!quiet.silent);
    assert!(quiet.centroid_hz.is_none());
}

#[test]
fn full_scale_counts_and_silence_has_no_levels() {
    let level = measure(&[-1.0, 1.0, 1.1, 0.999], SAMPLE_RATE);
    assert_eq!(level.clipped_samples, 3);
    for samples in [&[][..], &[0.000_01; 2], &vec![0.0; SAMPLE_RATE as usize]] {
        let silence = measure(samples, SAMPLE_RATE);
        assert!(silence.silent);
        assert!(silence.peak_dbfs.is_none());
        assert!(silence.rms_dbfs.is_none());
        assert!(silence.lufs.is_none());
        assert!(silence.centroid_hz.is_none());
        assert!(silence.low_db.is_none());
        assert!(silence.low_mid_db.is_none());
        assert!(silence.mid_db.is_none());
        assert!(silence.high_db.is_none());
        assert_eq!(silence.clipped_samples, 0);
    }
}
