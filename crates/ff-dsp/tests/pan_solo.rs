//! Pan and solo in offline renders.

use std::f32::consts::SQRT_2;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, render};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("pan and solo"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "A4", "0", "0.25"]);
    doc
}

#[test]
fn pan_keeps_constant_power_and_silences_the_far_channel_at_the_ends() {
    let mut doc = song();
    let centre = render(doc.project(), Some(0.0));
    let centre_frames = centre.as_chunks::<2>().0;
    let (peak, &[mono, _]) = centre_frames
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a[0].abs().total_cmp(&b[0].abs()))
        .unwrap();
    assert!(mono.abs() > 0.01);
    for step in -10..=10 {
        let pan = (f64::from(step) / 10.0).to_string();
        edit(&mut doc, "track pan", &["t1", &pan]);
        let audio = render(doc.project(), Some(0.0));
        let frames = audio.as_chunks::<2>().0;
        let [left, right] = frames[peak].map(|sample| sample / mono);
        assert!(
            (left * left + right * right - 2.0).abs() < 1e-6,
            "pan {pan}"
        );
        match step {
            -10 => {
                for (&[left, right], &[mono, _]) in frames.iter().zip(centre_frames) {
                    assert_eq!(right.abs().to_bits(), 0);
                    assert!((left - mono * SQRT_2).abs() < 1e-6);
                }
            }
            0 => assert_eq!(audio, centre),
            10 => assert!(frames.iter().all(|frame| frame[0].abs().to_bits() == 0)),
            _ => {}
        }
    }
}

#[test]
fn solo_overrides_mute_without_affecting_individual_track_renders() {
    let mut doc = song();
    let lead = render(doc.project(), Some(0.0));
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "note add", &["t2", "C3", "0", "0.25"]);
    edit(&mut doc, "track mute", &["t1", "on"]);
    let bass = render(doc.project(), Some(0.0));
    assert_ne!(lead, bass);
    edit(&mut doc, "track solo", &["t1"]);
    assert_eq!(render(doc.project(), Some(0.0)), lead);

    let mut bass_track = Render::track_range(
        doc.project(),
        "t2",
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .unwrap();
    let mut samples = vec![0.0; bass.len()];
    assert_eq!(bass_track.read(&mut samples), bass.len() / 2);
    assert_eq!(samples, bass);

    edit(&mut doc, "track solo", &["t1", "off"]);
    assert_eq!(render(doc.project(), Some(0.0)), bass);
}
