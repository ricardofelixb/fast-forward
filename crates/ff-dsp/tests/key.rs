//! Key and tuning estimation on generated audio and note histograms.
#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use ff_dsp::{MIN_KEY_CONFIDENCE, chroma, estimate_key};

const RATE: u32 = 48_000;
const EM: &[&[u8]] = &[&[52, 59, 67], &[57, 60, 64], &[59, 62, 66], &[52, 59, 67]];

#[expect(clippy::cast_possible_truncation, reason = "synthesize f32 PCM")]
fn tones(chords: &[&[u8]], rate: u32, frames: u32, cents: f64) -> Vec<[f32; 2]> {
    chords
        .iter()
        .flat_map(|chord| {
            let steps: Vec<_> = chord
                .iter()
                .map(|&midi| {
                    let hz = 440.0 * 2.0_f64.powf((f64::from(midi) - 69.0 + cents / 100.0) / 12.0);
                    TAU * hz / f64::from(rate)
                })
                .collect();
            (0..frames).map(move |i| {
                let fade = (f64::from(i.min(frames - 1 - i)) / (0.005 * f64::from(rate))).min(1.0);
                let sample = steps
                    .iter()
                    .flat_map(|step| {
                        (1..=6)
                            .map(move |n| (step * f64::from(i) * f64::from(n)).sin() / f64::from(n))
                    })
                    .sum::<f64>();
                [(0.1 * fade * sample) as f32; 2]
            })
        })
        .collect()
}

#[test]
fn minor_progression_tracks_tuning_and_wrapping_at_native_rates() {
    let at_48k = chroma(&tones(EM, RATE, RATE, 0.0), RATE).unwrap();
    for (rate, cents, expected_root, expected_tuning, tolerance) in [
        (RATE, 0.0, 4, 0.0, 3.0),
        (44_100, 0.0, 4, at_48k.tuning_cents, 2.0),
        (96_000, 0.0, 4, at_48k.tuning_cents, 2.0),
        (RATE, 30.0, 4, 30.0, 4.0),
        (RATE, 60.0, 5, -40.0, 4.0),
    ] {
        let reading = chroma(&tones(EM, rate, rate, cents), rate).unwrap();
        let key = estimate_key(&reading.bins).unwrap();
        assert_eq!(
            (key.root, key.minor),
            (expected_root, true),
            "{reading:?} {key:?}"
        );
        assert!(key.confidence >= 0.3, "{key:?}");
        assert!(
            (reading.tuning_cents - expected_tuning).abs() <= tolerance,
            "{rate} Hz, {cents} cents: {reading:?}"
        );
        assert!(reading.bins.contains(&1.0));
    }
}

#[test]
fn major_keys_can_come_from_chords_or_a_melody() {
    let chords: &[&[u8]] = &[&[60, 64, 67], &[53, 57, 65], &[55, 59, 62], &[60, 64, 67]];
    let g_scale: &[&[u8]] = &[&[67], &[69], &[71], &[72], &[74], &[76], &[78], &[79]];
    for (notes, frames, root) in [(chords, RATE, 0), (g_scale, RATE / 3, 7)] {
        let reading = chroma(&tones(notes, RATE, frames, 0.0), RATE).unwrap();
        let key = estimate_key(&reading.bins).unwrap();
        assert_eq!((key.root, key.minor), (root, false), "{reading:?} {key:?}");
    }
}

#[test]
fn silence_short_audio_and_noise_do_not_produce_a_confident_key() {
    assert!(chroma(&vec![[0.0; 2]; 8192], RATE).is_none());
    assert!(chroma(&tones(&EM[..1], RATE, RATE / 100, 0.0), RATE).is_none());
    let mut state = 42_u32;
    let noise: Vec<_> = (0..4 * RATE)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [f32::from(u16::try_from(state >> 16).expect("upper 16 bits")) / 32_768.0 - 1.0; 2]
        })
        .collect();
    let reading = chroma(&noise, RATE).unwrap();
    let key = estimate_key(&reading.bins).unwrap();
    assert!(key.confidence < MIN_KEY_CONFIDENCE, "{reading:?} {key:?}");
}

#[test]
fn relative_keys_are_ranked_but_do_not_reduce_confidence() {
    let mut notes = [1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
    let major = estimate_key(&notes).unwrap();
    assert_eq!((major.root, major.minor), (0, false));
    assert_eq!(major.alternatives.len(), 3);
    assert_eq!(
        (major.alternatives[0].0, major.alternatives[0].1),
        (9, true)
    );
    // C major scores 0.7564; its closest rival with different notes is G major at 0.6775.
    assert!((major.confidence - 0.40).abs() < 1e-9, "{major:?}");

    notes[9] = 2.0;
    let minor = estimate_key(&notes).unwrap();
    assert_eq!((minor.root, minor.minor), (9, true));
    assert_eq!(
        (minor.alternatives[0].0, minor.alternatives[0].1),
        (0, false)
    );
    assert!((minor.confidence - 0.87).abs() < 1e-9, "{minor:?}");

    // Raising the tonic further can move the relative key down the list.
    notes[9] = 8.0;
    let minor = estimate_key(&notes).unwrap();
    assert_eq!((minor.root, minor.minor), (9, true));
    assert_ne!(
        (minor.alternatives[0].0, minor.alternatives[0].1),
        (0, false)
    );
}

#[test]
fn tied_rotations_prefer_the_lower_root() {
    let bins = [1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0];
    let key = estimate_key(&bins).unwrap();
    assert!(key.root < 2, "{key:?}");
    for (position, (root, minor, _)) in key.alternatives.iter().enumerate() {
        assert_eq!(
            usize::from(*root),
            usize::from(key.root) + 2 * (position + 1)
        );
        assert_eq!(*minor, key.minor);
    }
    assert!(key.confidence < f64::EPSILON);
}

#[test]
fn empty_single_class_and_flat_histograms_have_no_estimate() {
    let mut single = [0.0; 12];
    single[4] = 1.0;
    for bins in [[0.0; 12], single, [1.0; 12]] {
        assert!(estimate_key(&bins).is_none());
    }
}
