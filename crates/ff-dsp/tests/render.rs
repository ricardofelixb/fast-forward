//! Observable properties of the offline mixer.

use ff_core::{Command, Document, Project};
use ff_dsp::{Mixer, Render, SAMPLE_RATE, render};

fn song() -> Document {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: None,
        patch: None,
        audio: false,
        position: None,
    })
    .expect("a fresh project can add a track");
    doc
}

fn add(doc: &mut Document, pitch: &str) {
    doc.execute(Command::NoteAdd {
        track: "t1".into(),
        pitch: pitch.parse().expect("fixture is a note name"),
        start: "0".parse().expect("zero is a beat count"),
        length: "1".parse().expect("one is a beat count"),
        vel: 100,
    })
    .expect("the fixture has a track and valid note");
}

#[test]
fn render_is_repeatable_and_stops_after_release() {
    let mut doc = song();
    for pitch in ["C4", "E4", "G4", "B4", "D5", "F5"] {
        add(&mut doc, pitch);
    }
    let audio = render(doc.project(), None);
    assert!(
        audio
            .iter()
            .zip(render(doc.project(), None))
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert_eq!(audio.len(), (31_200 + 4_800) * 2);
    let peak = audio.iter().map(|sample| sample.abs()).fold(0.0, f32::max);
    assert!(peak > 0.1 && peak < 1.0, "peak was {peak}");
    assert_eq!(render(doc.project(), Some(1.0)).len(), 72_000 * 2);
    assert_eq!(render(doc.project(), Some(0.0)).len(), 24_000 * 2);
}

#[test]
fn a4_has_a_440_hz_fundamental() {
    let mut doc = song();
    add(&mut doc, "A4");
    let audio = render(doc.project(), None);
    // Search the sustain: don't count the attack or release as pitch.
    let sustain = &audio[9_600 * 2..21_600 * 2];
    let strongest = (380..=1_400)
        .max_by(|&a, &b| power(sustain, a).total_cmp(&power(sustain, b)))
        .unwrap();
    assert!((436..=444).contains(&strongest), "peak at {strongest} Hz");
}

fn power(samples: &[f32], hz: u32) -> f64 {
    let delta = std::f64::consts::TAU * f64::from(hz) / f64::from(SAMPLE_RATE);
    let (mut re, mut im) = (0.0, 0.0);
    for (i, frame) in samples.as_chunks::<2>().0.iter().enumerate() {
        let (sin, cos) = (i as f64 * delta).sin_cos();
        re += f64::from(frame[0]) * cos;
        im += f64::from(frame[0]) * sin;
    }
    re * re + im * im
}

#[test]
fn track_volume_and_mute_apply_in_the_mixer() {
    let mut doc = song();
    add(&mut doc, "A4");
    let mut project = serde_json::to_value(doc.project()).unwrap();
    project["tracks"][0]["volume_db"] = serde_json::json!(-6.0);
    let attenuated = serde_json::from_value(project.clone()).unwrap();
    let mut a = [0.0; 1024];
    let mut b = [0.0; 1024];
    Mixer::new(doc.project()).process(&mut a);
    Mixer::new(&attenuated).process(&mut b);
    for (a, b) in a.iter().zip(b) {
        assert!((a * 10.0_f32.powf(-6.0 / 20.0) - b).abs() < 1e-6);
    }
    project["tracks"][0]["muted"] = serde_json::json!(true);
    let muted = serde_json::from_value(project).unwrap();
    assert!(
        render(&muted, None)
            .iter()
            .all(|sample| sample.abs() < f32::EPSILON)
    );
}

#[test]
fn track_render_matches_the_mix_and_ignores_mute_and_other_tracks() {
    let mut doc = song();
    add(&mut doc, "A4");
    let from = "0.25".parse().unwrap();
    let to = Some("0.75".parse().unwrap());
    let tail = Some(0.25);
    let mix = read_render(Render::range(doc.project(), from, to, tail, SAMPLE_RATE));
    assert_eq!(mix.len(), 24_000 * 2);
    let end_to_end = read_render(Render::new(doc.project(), None));
    for args in [
        ["track mute", "t1", "on"].as_slice(),
        &["track add", "other"],
        &["note add", "t2", "C3", "0", "8"],
    ] {
        doc.execute(Command::parse_text(args[0], &args[1..]).unwrap())
            .unwrap();
    }
    let solo =
        read_render(Render::track_range(doc.project(), "t1", from, to, tail, SAMPLE_RATE).unwrap());
    assert_eq!(solo, mix);
    let solo_default = read_render(
        Render::track_range(
            doc.project(),
            "t1",
            ff_core::Ticks::ZERO,
            None,
            None,
            SAMPLE_RATE,
        )
        .unwrap(),
    );
    assert_eq!(solo_default, end_to_end);
}

fn read_render(mut render: Render) -> Vec<f32> {
    let mut buffer = [0.0; 1024];
    let mut samples = Vec::new();
    loop {
        let frames = render.read(&mut buffer);
        if frames == 0 {
            return samples;
        }
        samples.extend_from_slice(&buffer[..frames * 2]);
    }
}

#[test]
fn a_full_track_steals_the_oldest_voice() {
    let mut crowded = song();
    let mut reference = song();
    crowded
        .execute(Command::NoteAdd {
            track: "t1".into(),
            pitch: "C3".parse().unwrap(),
            start: "0".parse().unwrap(),
            length: "4".parse().unwrap(),
            vel: 100,
        })
        .unwrap();
    for doc in [&mut crowded, &mut reference] {
        for _ in 0..16 {
            doc.execute(Command::NoteAdd {
                track: "t1".into(),
                pitch: "A4".parse().unwrap(),
                start: "1".parse().unwrap(),
                length: "1".parse().unwrap(),
                vel: 100,
            })
            .unwrap();
        }
    }
    let crowded = render(crowded.project(), None);
    let reference = render(reference.project(), None);
    let after_steal = 24_000 * 2..reference.len();
    assert_eq!(&crowded[after_steal.clone()], &reference[after_steal]);
    assert_eq!(crowded.len(), (96_000 + 4_800) * 2);
}

#[test]
fn empty_project_is_a_tenth_of_a_second_of_silence() {
    let silence = render(&Project::new("empty"), Some(1.0));
    assert_eq!(silence.len(), 4_800 * 2);
    assert!(silence.iter().all(|sample| sample.abs() < f32::EPSILON));
}
