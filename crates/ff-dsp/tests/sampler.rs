//! Sampler voices render the pool PCM at the note's pitch.
#![forbid(unsafe_code)]

use std::sync::Arc;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, Pcm, Render, SAMPLE_RATE};

const FILE: &str = "audio/tone.wav";
const HZ: f64 = 441.0;

fn song(note: &str, reference: &str) -> Project {
    let mut doc = Document::new(Project::new("song"));
    for (name, args) in [
        ("patch new", &["pad"][..]),
        ("block add", &["pad", "sampler"]),
        ("block set", &["pad", "sampler1.key", "69"]),
        ("block set", &["pad", "sampler1.sample", reference]),
        ("cable add", &["pad", "sampler1.out", "out.in"]),
        ("track add", &["lead", "--patch", "pad"]),
        ("note add", &["t1", note, "0", "4"]),
    ] {
        doc.execute(Command::parse_text(name, args).expect("valid command"))
            .expect("valid sampler edit");
    }
    doc.project().clone()
}

#[expect(clippy::cast_possible_truncation, reason = "PCM samples are f32")]
fn tone(rate: u32, right: f32) -> AudioPool {
    let mut pool = AudioPool::default();
    pool.insert(
        FILE.into(),
        Arc::new(Pcm {
            rate,
            frames: (0..rate)
                .map(|i| {
                    let sample =
                        (std::f64::consts::TAU * HZ * f64::from(i) / f64::from(rate)).cos();
                    [sample as f32, sample as f32 * right]
                })
                .collect(),
        }),
    );
    pool
}

fn playback(project: &Project, pool: &AudioPool) -> Vec<f32> {
    let mut render = Render::with_audio(
        project,
        pool,
        None,
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("render sampler");
    let mut out = vec![0.0; render.max_frames() * 2];
    let written = render.read(&mut out);
    out.truncate(written * 2);
    out.into_iter().step_by(2).collect()
}

fn frequency(samples: &[f32]) -> f64 {
    let crossings: Vec<_> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.0 && pair[1] > 0.0)
        .map(|(i, _)| i)
        .collect();
    assert!(crossings.len() > 1, "audible tone with zero crossings");
    (crossings.len() - 1) as f64 * f64::from(SAMPLE_RATE)
        / (crossings[crossings.len() - 1] - crossings[0]) as f64
}

#[test]
fn pitched_sample_plays_once_and_deterministically() {
    let pool = tone(SAMPLE_RATE, 1.0);
    let root = song("69", FILE);
    let original = playback(&root, &pool);
    let higher = playback(&song("76", FILE), &pool);
    let ratio = 2.0_f64.powf(7.0 / 12.0);
    for (samples, step) in [(&original, 1.0), (&higher, ratio)] {
        assert!((frequency(samples) - HZ * step).abs() < 1.0);
        let last = samples
            .iter()
            .rposition(|sample| sample.abs() > 0.0001)
            .unwrap();
        assert!(((last + 1) as f64 - f64::from(SAMPLE_RATE) / step).abs() < 1.0);
    }
    assert_eq!(original, playback(&root, &pool));
}

#[test]
fn missing_and_unset_samples_are_silent_and_stereo_is_averaged() {
    let root = song("69", FILE);
    let stereo = playback(&root, &tone(44_100, 1.0));
    let left = playback(&root, &tone(44_100, 0.0));
    assert!((frequency(&left) - HZ).abs() < 1.0);
    assert!(
        stereo
            .iter()
            .zip(left)
            .all(|(full, half)| (*full / 2.0 - half).abs() < f32::EPSILON)
    );
    assert!(
        playback(&root, &AudioPool::default())
            .iter()
            .all(|x| x.abs() < f32::EPSILON)
    );
    assert!(
        playback(&song("69", ""), &tone(SAMPLE_RATE, 1.0))
            .iter()
            .all(|x| x.abs() < f32::EPSILON)
    );
}
