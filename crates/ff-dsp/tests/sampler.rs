//! Sampler voices render the pool PCM at the note's pitch.
#![forbid(unsafe_code)]

use std::sync::Arc;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, Pcm, Render, SAMPLE_RATE};
use serde_json::{Value, json};

const FILE: &str = "audio/tone.wav";
const HZ: f64 = 441.0;

fn song(note: &str, reference: &str) -> Project {
    let mut doc = Document::new(Project::new("song"));
    for (name, args) in [
        ("patch new", &["mypad"][..]),
        ("block add", &["mypad", "sampler"]),
        ("block set", &["mypad", "sampler1.key", "69"]),
        ("block set", &["mypad", "sampler1.sample", reference]),
        ("cable add", &["mypad", "sampler1.out", "out.in"]),
        ("track add", &["lead", "--patch", "mypad"]),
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

fn kit(data: &mut Value) {
    data["kits"] = json!([{ "name": "beats", "pads": [
        { "note": 36, "label": "Kick", "patch": "mypad", "pitch": 69 },
        { "note": 38, "label": "Snare", "patch": "mypad", "pitch": 69 }
    ] }]);
    data["tracks"][0]["patch"] = json!("beats");
}

fn read(mut render: Render) -> Vec<f32> {
    let mut stereo = vec![0.0; render.max_frames() * 2];
    let frames = render.read(&mut stereo);
    stereo.truncate(frames * 2);
    stereo
}

#[test]
fn mapped_sample_keeps_pitch_velocity_tails_and_scoped_output() {
    let mut doc = Document::new(song("69", FILE));
    for (name, args) in [
        ("cable remove", &["mypad", "sampler1.out", "out.in"][..]),
        ("block add", &["mypad", "reverb"]),
        ("cable add", &["mypad", "sampler1.out", "reverb1.in"]),
        ("cable add", &["mypad", "reverb1.out", "out.in"]),
        ("return add", &["space", "--effect", "reverb"]),
        ("send set", &["t1", "r1", "-6"]),
        ("clip loop", &["c1", "2"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let mut data = serde_json::to_value(doc.project()).unwrap();
    data["tracks"][0]["clips"][0]["notes"][0]["vel"] = json!(77);
    let plain: Project = serde_json::from_value(data.clone()).unwrap();
    kit(&mut data);
    data["tracks"][0]["clips"][0]["notes"][0]["pitch"] = json!(36);
    let mapped: Project = serde_json::from_value(data.clone()).unwrap();
    data["tracks"][0]["clips"][0]["notes"][0]["pitch"] = json!(37);
    let unmapped: Project = serde_json::from_value(data).unwrap();
    let pool = tone(SAMPLE_RATE, 0.5);
    let track = |project, from, tail| {
        Render::with_audio(project, &pool, Some("t1"), from, None, tail, SAMPLE_RATE).unwrap()
    };
    let wet = read(track(&plain, Ticks::ZERO, None));
    assert_ne!(wet[0], 0.0);
    assert!(
        wet.as_chunks::<2>()
            .0
            .iter()
            .any(|[l, r]| (l - r).abs() > 1e-6)
    );
    assert!(wet.len() > 8 * 24_000 * 2);
    assert_eq!(read(track(&mapped, Ticks::ZERO, None)), wet);
    let from = Ticks::ceil_beats(4.5).unwrap();
    assert_eq!(read(track(&mapped, from, None)), wet[108_000 * 2..]);
    assert!(
        read(track(&unmapped, Ticks::ZERO, None))
            .iter()
            .all(|&x| x == 0.0)
    );

    let send = |project| {
        Render::return_with_audio(project, &pool, "r1", Ticks::ZERO, None, None, SAMPLE_RATE)
            .unwrap()
    };
    let expected = send(&plain).measure();
    assert!(expected.peak_dbfs.is_some());
    assert_eq!(send(&mapped).measure(), expected);
    assert_eq!(send(&mapped).measure(), expected);
    assert_eq!(expected.clipped_samples, 0);
}

#[test]
fn mapped_pads_steal_independently_even_when_both_play_the_same_pitch() {
    let mut data = serde_json::to_value(song("69", FILE)).unwrap();
    kit(&mut data);
    let mut kick = (1..=17)
        .map(|id| json!({"id":format!("n{id}"), "pitch":36, "start":0, "length":0.5, "vel":id}))
        .collect::<Vec<_>>();
    let mut snare = json!({"id":"n18", "pitch":38, "start":0, "length":1, "vel":7});
    kick[0]["vel"] = json!(127); // First voice is stolen on the same frame.
    let mut notes = kick.clone();
    notes.push(snare.clone());
    data["next_id"]["note"] = json!(19);
    data["tracks"][0]["clips"][0]["notes"] = json!(notes);
    let mapped: Project = serde_json::from_value(data.clone()).unwrap();

    data["tracks"][0]["patch"] = json!("mypad");
    for note in &mut kick[1..] {
        note["pitch"] = json!(69);
    }
    data["tracks"][0]["clips"][0]["notes"] = json!(&kick[1..]);
    let kicks: Project = serde_json::from_value(data.clone()).unwrap();
    snare["pitch"] = json!(69);
    data["tracks"][0]["clips"][0]["notes"] = json!([snare]);
    let snares: Project = serde_json::from_value(data).unwrap();

    let pool = tone(SAMPLE_RATE, 1.0);
    let scoped = |project| {
        read(
            Render::with_audio(
                project,
                &pool,
                Some("t1"),
                Ticks::ZERO,
                None,
                None,
                SAMPLE_RATE,
            )
            .unwrap(),
        )
    };
    let mut expected = scoped(&snares);
    for (total, kick) in expected.iter_mut().zip(scoped(&kicks)) {
        *total += kick;
    }
    let actual = scoped(&mapped);
    assert_eq!(actual.len(), expected.len());
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-7)
    );
    assert_eq!(actual, scoped(&mapped));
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
