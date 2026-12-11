//! Read third-octave levels from renders of signals with known frequency content.

use std::{f64::consts::TAU, sync::Arc};

use ff_core::{Project, Ticks};
use ff_dsp::{AudioPool, Pcm, Render, SAMPLE_RATE, SpectrumReading};
use serde_json::json;

fn reading(frames: Box<[[f32; 2]]>) -> SpectrumReading {
    let seconds = frames.len() as f64 / f64::from(SAMPLE_RATE);
    let project: Project = serde_json::from_value(json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "master": {"volume_db":0,"limiter":false},
        "tracks": [{"id":"t1","name":"signal","kind":"audio","volume_db":0,"muted":false,
            "pan":0,"soloed":false,"sends":[],"automation":[],"patch":"init",
            "clips":[{"id":"c1","start":0,"length":2,"loops":1,"notes":[],
                "audio":{"file":"signal.wav","seconds":seconds,"offset":0,"gain_db":0}}]}],
        "returns": [], "next_id": {"track":2,"note":1,"clip":2,"return":1}
    }))
    .expect("valid audio project");
    let mut pool = AudioPool::default();
    pool.insert(
        "signal.wav".into(),
        Arc::new(Pcm {
            rate: SAMPLE_RATE,
            frames,
        }),
    );
    Render::with_audio(
        &project,
        &pool,
        None,
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("render at the measurement sample rate")
    .try_spectrum()
    .expect("native render succeeds")
}

#[expect(clippy::cast_possible_truncation, reason = "rendered samples are f32")]
fn sine(hz: f64, dbfs: f64) -> Box<[[f32; 2]]> {
    let amplitude = 10.0_f64.powf(dbfs / 20.0);
    (0..SAMPLE_RATE)
        .map(|i| {
            let phase = TAU * f64::from(i) * hz / f64::from(SAMPLE_RATE);
            [(amplitude * phase.sin()) as f32; 2]
        })
        .collect()
}

#[test]
fn tones_land_in_their_bands_at_the_right_level() {
    for (hz, center) in [(1_000.0, 1_000.0), (60.0, 63.0)] {
        let report = reading(sine(hz, -12.0));
        let bands = report.bands;
        assert_eq!(bands.len(), 31);
        let peak = bands
            .iter()
            .enumerate()
            .filter_map(|(i, band)| Some((i, band.level_db?)))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap();
        let (index, level) = peak;
        assert!((bands[index].hz - center).abs() < f64::EPSILON);
        assert!((level + 12.0).abs() < 0.5, "{hz} Hz: {level} dBFS");
        assert!(bands[index].relative_db.unwrap().abs() < 0.5);
        assert!((report.rms_dbfs.unwrap() + 12.0).abs() < 0.5);
        if hz > 100.0 {
            for neighbor in [&bands[index - 1], &bands[index + 1]] {
                assert!(neighbor.level_db.is_none_or(|db| db < level - 20.0));
            }
        }
    }
}

#[test]
fn broadband_band_sum_matches_full_band_power() {
    let mut seed = 41_u32;
    let mut smooth = 0.0_f32;
    let noise = (0..SAMPLE_RATE)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = seed as f32 / 2.0_f32.powi(31) - 1.0;
            smooth = 0.8 * smooth + 0.2 * white;
            [smooth; 2]
        })
        .collect();
    let report = reading(noise);
    let sum: f64 = report
        .bands
        .iter()
        .filter_map(|band| band.level_db.map(|db| 10.0_f64.powf(db / 10.0)))
        .sum();
    assert!((10.0 * sum.log10() - report.rms_dbfs.unwrap()).abs() < 0.5);
}

#[test]
fn silence_and_opposite_channels_have_no_levels() {
    let mut opposite = sine(1_000.0, -12.0);
    for [left, right] in &mut opposite {
        *right = -*left;
    }
    for frames in [
        vec![[0.0; 2]; SAMPLE_RATE as usize].into_boxed_slice(),
        opposite,
    ] {
        let report = reading(frames);
        assert!(report.silent);
        assert!(report.rms_dbfs.is_none());
        assert!(
            report
                .bands
                .iter()
                .all(|band| band.level_db.is_none() && band.relative_db.is_none())
        );
    }
}
