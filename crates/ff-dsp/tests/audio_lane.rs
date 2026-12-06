//! Audio clips share the mixer timeline and track gain with note clips.
#![forbid(unsafe_code)]

use std::sync::Arc;

use ff_core::{Project, Ticks};
use ff_dsp::{AudioPool, Mixer, Pcm, Render, SAMPLE_RATE, render};
use serde_json::json;

fn song(length: f64, loops: u32, offset: f64, gain: f64, volume: f64, muted: bool) -> Project {
    serde_json::from_value(json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "master": {"volume_db":0,"limiter":false},
        "tracks": [{"id":"t1","name":"ramp","kind":"audio","volume_db":volume,"muted":muted,
            "pan":0,"soloed":false,"sends":[],"automation":[],"patch":"init",
            "clips":[{"id":"c1","start":2,"length":length,"loops":loops,"notes":[],
                "audio":{"file":"audio/ramp.wav","seconds":1,"offset":offset,"gain_db":gain}}]}],
        "returns": [], "next_id": {"track":2,"note":1,"clip":2,"return":1}
    }))
    .expect("valid audio project")
}

fn ramp() -> AudioPool {
    let frames = (0..48_000_u16)
        .map(|index| [f32::from(index) / 48_000.0; 2])
        .collect();
    let mut pool = AudioPool::default();
    pool.insert(
        "audio/ramp.wav".into(),
        Arc::new(Pcm {
            rate: SAMPLE_RATE,
            frames,
        }),
    );
    pool
}

fn playback(project: &Project, pool: &AudioPool) -> Vec<[f32; 2]> {
    let mut render = Render::with_audio(
        project,
        pool,
        None,
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("render the whole project");
    let mut out = vec![0.0; render.max_frames() * 2];
    let written = render.read(&mut out);
    out.as_chunks::<2>().0[..written].to_vec()
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

fn silent(frames: &[[f32; 2]]) -> bool {
    frames
        .iter()
        .flatten()
        .all(|sample| sample.abs() < f32::EPSILON)
}

#[test]
fn ramp_starts_at_beat_two_and_sets_render_end() {
    let out = playback(&song(2.0, 1, 0.0, 0.0, 0.0, false), &ramp());
    assert_eq!(out.len(), 96_000);
    assert!(silent(&out[..48_000]));
    near(out[48_000 + 128][0], 128.0 / 48_000.0);
    near(out[72_000][0], 0.5);
    assert!(out[95_967][0] < 0.52);
    assert!(out[95_999][0] < 0.02);
}

#[test]
fn each_pass_restarts_at_offset_and_cuts_at_the_clip_end() {
    let out = playback(&song(1.0, 3, 0.25, -6.0, 0.0, false), &ramp());
    assert_eq!(out.len(), 120_000);
    for start in [48_000, 72_000, 96_000] {
        assert!(out[start][0] < 0.003);
        near(out[start + 12_000][0], 0.5 * 10.0_f32.powf(-6.0 / 20.0));
        assert!(out[start + 23_999][0] < 0.01);
    }
    let out = playback(&song(3.0, 1, 0.25, 0.0, 0.0, false), &ramp());
    assert!(silent(&out[84_000..]));
}

#[test]
fn track_gain_and_mute_apply_to_audio() {
    let pool = ramp();
    let low = playback(&song(2.0, 1, 0.0, 0.0, -6.0, false), &pool);
    near(low[72_000][0], 0.5 * 10.0_f32.powf(-6.0 / 20.0));
    let muted = playback(&song(2.0, 1, 0.0, 0.0, 0.0, true), &pool);
    assert!(silent(&muted));
}

#[test]
fn empty_pool_preserves_note_render_and_is_silent_on_live_audio_tracks() {
    let mut doc = ff_core::Document::new(Project::new("notes"));
    for (command, args) in [
        ("track add", &["lead"][..]),
        ("note add", &["t1", "C4", "0", "1"][..]),
    ] {
        doc.execute(ff_core::Command::parse_text(command, args).expect("valid command"))
            .expect("edit notes");
    }
    let pool = AudioPool::default();
    let expected = render(doc.project(), Some(0.0));
    assert_eq!(playback(doc.project(), &pool), expected.as_chunks::<2>().0);
    let mut mixer = Mixer::live_with(&song(2.0, 1, 0.0, 0.0, 0.0, false), SAMPLE_RATE, &pool);
    for frame in 48_000..49_000 {
        assert_eq!(mixer.next_live_frame(Some(frame)), [0.0; 2]);
    }
}
