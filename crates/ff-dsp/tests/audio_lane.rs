//! Audio clips share the mixer timeline and track gain with note clips.
#![forbid(unsafe_code)]

use std::sync::Arc;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, ClipTransform, Mixer, Pcm, Render, SAMPLE_RATE, live_changes, render};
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
fn split_audio_keeps_the_source_phase_and_outer_fades() {
    for (loops, cut, offset) in [(1, "2.5001", 0.4), (3, "4.5001", 0.4), (3, "4", 0.15)] {
        let mut raw = json!(song(2.0, loops, 0.15, -6.0, 0.0, false));
        raw["tempo"] = json!(137.0);
        let audio = &mut raw["tracks"][0]["clips"][0]["audio"];
        audio["source_tempo"] = json!(120.0);
        audio["pitch_cents"] = json!(300);
        audio["swing"] = json!({"grid":"eighth", "amount":50.0});
        audio["fade_in"] = json!(0.125);
        audio["fade_out"] = json!(0.2);
        audio["crossfade"] = json!(0.125);
        let original: Project = serde_json::from_value(raw).unwrap();
        let audio = original.clip("c1").unwrap().1.audio().unwrap();
        let mut pool = ramp();
        let transform = ClipTransform::for_clip(audio, original.tempo()).unwrap();
        let prepared = transform.prepare(pool.get(audio.file()).unwrap());
        pool.insert_prepared(audio.file().into(), transform, Arc::new(prepared));
        let before = playback(&original, &pool);
        let mut doc = Document::new(original);
        doc.execute(Command::parse_text("clip split", &["c1", cut]).unwrap())
            .unwrap();
        let left = doc.project().clip("c1").unwrap().1.audio().unwrap();
        let right = doc.project().clip("c2").unwrap().1.audio().unwrap();
        assert_eq!(
            (left.fade_in(), left.fade_out(), left.crossfade()),
            (0.125, 0.0, 0.125)
        );
        assert_eq!(
            (right.fade_in(), right.fade_out(), right.crossfade()),
            (0.0, 0.2, 0.0)
        );
        assert!((right.offset() - offset).abs() < 1e-9);
        assert_eq!(right.file(), left.file());
        assert_eq!(right.source_tempo(), left.source_tempo());
        assert_eq!(right.pitch_cents(), left.pitch_cents());
        assert_eq!(right.swing(), left.swing());
        assert_eq!(right.gain_db().to_bits(), left.gain_db().to_bits());
        let path = tempfile::tempdir().unwrap();
        let saved = path.path().join("split.ffp");
        doc.project().save(&saved).unwrap();
        let reopened = Project::load(&saved).unwrap();
        let after = playback(&reopened, &pool);
        assert_eq!(before.len(), after.len());
        assert_eq!(before.iter().zip(&after).position(|(a, b)| a != b), None);
    }
}

#[test]
fn splitting_a_muted_audio_clip_clamps_outer_fades_even_past_eof() {
    let mut raw = json!(song(4.0, 1, 0.4, 0.0, 0.0, false));
    let clip = &mut raw["tracks"][0]["clips"][0];
    clip["muted"] = json!(true);
    clip["audio"]["fade_in"] = json!(3.0);
    clip["audio"]["crossfade"] = json!(3.0);
    clip["audio"]["fade_out"] = json!(2.0);
    let mut doc = Document::new(serde_json::from_value(raw).unwrap());
    doc.execute(Command::parse_text("clip split", &["c1", "5"]).unwrap())
        .unwrap();
    let clips = doc.project().tracks()[0].clips();
    assert!(clips.iter().all(ff_core::Clip::muted));
    let left = clips[0].audio().unwrap();
    let right = clips[1].audio().unwrap();
    assert_eq!(
        (left.fade_in(), left.fade_out(), left.crossfade()),
        (3.0, 0.0, 3.0)
    );
    assert_eq!(
        (right.fade_in(), right.fade_out(), right.crossfade()),
        (0.0, 1.0, 0.0)
    );
    assert!((right.offset() - 1.9).abs() < 1e-9);
    let path = tempfile::tempdir().unwrap();
    let saved = path.path().join("split.ffp");
    doc.project().save(&saved).unwrap();
    assert_eq!(&Project::load(&saved).unwrap(), doc.project());
}

fn constant_pair() -> AudioPool {
    let mut pool = AudioPool::default();
    for (file, sample) in [
        ("audio/ramp.wav", [0.5, 0.0]),
        ("audio/second.wav", [0.0, 0.5]),
    ] {
        pool.insert(
            file.into(),
            Arc::new(Pcm {
                rate: SAMPLE_RATE,
                frames: vec![sample; 96_000].into_boxed_slice(),
            }),
        );
    }
    pool
}

#[test]
fn clip_fades_follow_the_curve_and_only_shape_the_first_and_last_pass() {
    let pool = constant_pair();
    for (curve, midpoint) in [
        ("linear", 0.5),
        ("equal_power", std::f32::consts::FRAC_1_SQRT_2),
        ("exponential", (10.0_f32.powf(1.5) - 1.0) / 999.0),
    ] {
        let mut project = json!(song(4.0, 3, 0.0, 0.0, 0.0, false));
        let audio = &mut project["tracks"][0]["clips"][0]["audio"];
        audio["fade_in"] = json!(2.0);
        audio["fade_out"] = json!(2.0);
        audio["curve"] = json!(curve);
        let out = playback(&serde_json::from_value(project).unwrap(), &pool);
        near(out[48_000][0], 0.0);
        near(out[72_000][0], 0.5 * midpoint);
        for middle in [120_000, 168_000, 216_000, 264_000] {
            near(out[middle][0], 0.5);
        }
        near(out[312_000][0], 0.5 * midpoint);
        near(out[335_999][0], 0.0);
    }
}

fn joint(crossfade: f64, offset: f64) -> Project {
    let mut project = json!(song(2.0, 1, 0.0, 0.0, 0.0, false));
    project["next_id"]["clip"] = json!(3);
    project["tracks"][0]["clips"]
        .as_array_mut()
        .expect("clip array")
        .push(json!({
            "id":"c2","start":4,"length":2,"loops":1,"notes":[],
            "audio":{"file":"audio/second.wav","seconds":2,"offset":offset,"gain_db":0,
                     "crossfade":crossfade}
        }));
    if crossfade > 0.0 {
        let clips = &mut project["tracks"][0]["clips"];
        clips[0]["audio"]["fade_out"] = json!(2);
        clips[0]["audio"]["curve"] = json!("linear");
        clips[1]["audio"]["fade_in"] = json!(2);
    }
    serde_json::from_value(project).expect("valid joint")
}

#[test]
fn crossfade_reads_both_sources_across_the_joint_and_leaves_gaps_alone() {
    let pool = constant_pair();
    let hard = playback(&joint(0.0, 0.25), &pool);
    near(hard[95_935][0], 0.5);
    near(hard[95_967][0], 0.25);
    assert!(silent(&hard[95_999..96_001]));
    near(hard[96_032][1], 0.25);
    near(hard[96_064][1], 0.5);

    let project = joint(1.0, 0.25);
    let out = playback(&project, &pool);
    near(out[83_999][0], 0.5);
    for frame in &out[84_000..108_000] {
        let power = frame[0].powi(2) + frame[1].powi(2);
        assert!((10.0 * (power / 0.25).log10()).abs() < 0.5);
    }
    near(out[96_000][0], 0.5 * std::f32::consts::FRAC_1_SQRT_2);
    near(out[96_000][1], out[96_000][0]);
    assert!(out[102_000][0] > 0.1, "the earlier clip reads past its end");
    near(out[108_000][1], 0.5);

    let out = playback(&joint(1.0, 0.0), &pool);
    near(out[90_000][1], 0.0);
    near(out[96_000][1], 0.5 * std::f32::consts::FRAC_1_SQRT_2);

    let mut doc = Document::new(project);
    doc.execute(Command::parse_text("clip move", &["c1", "1"]).unwrap())
        .unwrap();
    let out = playback(doc.project(), &pool);
    assert!(silent(&out[72_000..96_000]));
    near(out[120_000][1], 0.5 * std::f32::consts::FRAC_1_SQRT_2);
}

#[test]
fn disabling_either_neighbor_leaves_the_other_clips_own_fades() {
    let pool = constant_pair();
    let original = joint(1.0, 0.25);
    for (id, removed_index) in [("c1", 0), ("c2", 1)] {
        let mut doc = Document::new(original.clone());
        doc.execute(Command::parse_text("clip mute", &[id]).unwrap())
            .unwrap();
        let muted = doc.project();
        assert_eq!(
            live_changes(&original, muted, SAMPLE_RATE, (&pool, &pool)).len(),
            1
        );
        let mut isolated = json!(original);
        isolated["tracks"][0]["clips"]
            .as_array_mut()
            .unwrap()
            .remove(removed_index);
        let expected = playback(&serde_json::from_value(isolated).unwrap(), &pool);
        let out = playback(muted, &pool);
        assert_eq!(&out[..expected.len()], expected);
        assert!(silent(&out[expected.len()..]));
        let saved: Project = serde_json::from_value(json!(muted)).unwrap();
        assert!(saved.tracks()[0].clips()[removed_index].muted());
    }
}

#[test]
fn shared_file_plays_plain_or_shifted_pcm_and_detects_a_replacement() {
    let mut doc = Document::new(joint(0.0, 0.0));
    doc.execute(Command::parse_text("audio pitch", &["c2", "7"]).unwrap())
        .unwrap();
    let mut project = json!(doc.project());
    project["tracks"][0]["clips"][1]["audio"]["file"] = json!("audio/ramp.wav");
    let project: Project = serde_json::from_value(project).unwrap();
    let audio = project.tracks()[0].clips()[1].audio().unwrap();
    let transform = ClipTransform::for_clip(audio, project.tempo()).unwrap();
    let mut pool = constant_pair();
    let shifted = Arc::clone(pool.get("audio/second.wav").unwrap());
    pool.insert_prepared(audio.file().into(), transform, shifted);
    let out = playback(&project, &pool);
    assert_eq!(out[72_000], [0.5, 0.0]);
    assert_eq!(out[120_000], [0.0, 0.5]);

    assert!(live_changes(&project, &project, SAMPLE_RATE, (&pool, &pool)).is_empty());
    let mut updated = pool.clone();
    let plain = Arc::clone(pool.get("audio/ramp.wav").unwrap());
    updated.insert_prepared(audio.file().into(), transform, plain);
    assert_eq!(
        live_changes(&project, &project, SAMPLE_RATE, (&pool, &updated)).len(),
        1
    );
}

#[test]
fn a_crossfade_uses_each_clips_shifted_pcm_with_the_original_timing_and_envelope() {
    let original = joint(1.0, 0.25);
    let mut distinct = AudioPool::default();
    let pcm = |channel| {
        Arc::new(Pcm {
            rate: SAMPLE_RATE,
            frames: (0..48_000_u16)
                .map(|i| {
                    let mut frame = [0.0; 2];
                    frame[channel] = f32::from(i) / 96_000.0 + 0.125;
                    frame
                })
                .cycle()
                .take(96_000)
                .collect(),
        })
    };
    let (left, right) = (pcm(0), pcm(1));
    distinct.insert("audio/ramp.wav".into(), Arc::clone(&left));
    distinct.insert("audio/second.wav".into(), Arc::clone(&right));
    let expected = playback(&original, &distinct);

    let mut shared = json!(original);
    let clips = &mut shared["tracks"][0]["clips"];
    clips[0]["audio"]["pitch_cents"] = json!(-185);
    clips[1]["audio"]["pitch_cents"] = json!(700);
    clips[1]["audio"]["file"] = json!("audio/ramp.wav");
    let shared: Project = serde_json::from_value(shared).unwrap();
    let mut pool = ramp();
    for (clip, pcm) in shared.tracks()[0].clips().iter().zip([left, right]) {
        let audio = clip.audio().unwrap();
        let transform = ClipTransform::for_clip(audio, shared.tempo()).unwrap();
        pool.insert_prepared(audio.file().into(), transform, pcm);
    }
    assert_eq!(playback(&shared, &pool), expected);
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
    let mut doc = Document::new(Project::new("notes"));
    for (command, args) in [
        ("track add", &["lead"][..]),
        ("note add", &["t1", "C4", "0", "1"][..]),
    ] {
        doc.execute(Command::parse_text(command, args).expect("valid command"))
            .expect("edit notes");
    }
    let pool = AudioPool::default();
    let expected = render(doc.project(), Some(0.0));
    assert_eq!(playback(doc.project(), &pool), expected.as_chunks::<2>().0);
    let mut mixer = Mixer::live_with(&song(2.0, 1, 0.0, 0.0, 0.0, false), SAMPLE_RATE, &pool);
    for frame in 48_000..49_000 {
        assert_eq!(mixer.next_live_frame(frame, true), [0.0; 2]);
    }
}
