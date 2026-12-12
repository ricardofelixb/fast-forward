//! Clip windows bound sounding notes without rewriting their stored lengths.

#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, render};
use serde_json::json;

const PASS_SAMPLES: usize = 96_000 * 2;

fn edit(doc: &mut Document, command: &str, args: &[&str]) {
    doc.execute(Command::parse_text(command, args).expect("valid test command"))
        .expect("valid test edit");
}

fn phrase(count: &str, length: &str) -> Document {
    let mut doc = Document::new(Project::new("clips"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    edit(&mut doc, "clip loop", &["c1", count]);
    edit(&mut doc, "note add", &["t1", "C4", "1", length]);
    doc
}

fn samples(mut render: Render) -> Vec<f32> {
    let mut out = vec![0.0; render.max_frames() * 2];
    assert_eq!(render.read(&mut out) * 2, out.len());
    out
}

#[test]
fn repeats_sound_identical_and_extend_the_default_render() {
    let mut doc = phrase("3", "0.5");
    let repeated = render(doc.project(), Some(1.0));
    edit(&mut doc, "clip loop", &["c1", "1"]);
    let once = render(doc.project(), Some(1.0));
    assert_eq!(repeated.len() - once.len(), PASS_SAMPLES * 2);
    assert_eq!(&repeated[..once.len()], once);
    let end = Ticks::try_from(12.0).unwrap();
    edit(&mut doc, "clip loop", &["c1", "3"]);
    let full = samples(Render::range(
        doc.project(),
        Ticks::ZERO,
        Some(end),
        Some(0.0),
        SAMPLE_RATE,
    ));
    assert_eq!(full.len(), 3 * PASS_SAMPLES);
    assert!(
        full[..PASS_SAMPLES]
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );
    assert_equal_passes(&full);

    edit(&mut doc, "track mute", &["t1"]);
    let mix = samples(Render::range(
        doc.project(),
        Ticks::ZERO,
        Some(end),
        Some(0.0),
        SAMPLE_RATE,
    ));
    assert!(mix.iter().all(|sample| sample.abs() < f32::EPSILON));
    let solo = Render::track_range(
        doc.project(),
        "t1",
        Ticks::ZERO,
        Some(end),
        Some(0.0),
        SAMPLE_RATE,
    )
    .unwrap();
    assert_eq!(samples(solo), full);
}

#[test]
fn every_pass_releases_at_its_end_even_if_the_stored_note_is_longer() {
    let mut doc = phrase("3", "8");
    let from = Ticks::try_from(1.0).unwrap();
    let to = Ticks::try_from(13.0).unwrap();
    let audio = |project: &Project| {
        samples(Render::range(
            project,
            from,
            Some(to),
            Some(0.0),
            SAMPLE_RATE,
        ))
    };
    let cut = audio(doc.project());
    edit(&mut doc, "note set", &["n1", "--length", "3"]);
    assert_eq!(cut, audio(doc.project()));
    assert_equal_passes(&cut);
}

fn assert_equal_passes(samples: &[f32]) {
    assert_eq!(samples.len(), 3 * PASS_SAMPLES);
    let (passes, _) = samples.as_chunks::<PASS_SAMPLES>();
    for pass in &passes[1..] {
        assert_eq!(pass, &passes[0]);
    }
}

#[test]
fn releases_at_next_clip_even_if_the_stored_note_is_longer() {
    let mut doc = Document::new(Project::new("clips"));
    for (command, args) in [
        ("track add", ["lead"].as_slice()),
        ("note add", &["t1", "G4", "8", "1"]),
        ("note add", &["t1", "C4", "2", "8"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let project = doc.project();
    let clipped = render(project, None);
    let mut reference = serde_json::to_value(project).unwrap();
    reference["tracks"][0]["clips"][0]["notes"][0]["length"] = json!(6);
    let shortened = render(&serde_json::from_value(reference.clone()).unwrap(), None);
    assert_eq!(clipped, shortened);

    // Let the same long note play in full, with no intervening clip boundary.
    let clips = reference["tracks"][0]["clips"].as_array_mut().unwrap();
    let next = clips.pop().unwrap();
    clips[0]["length"] = json!(12);
    clips[0]["span_ticks"] = json!(11520);
    clips[0]["notes"][0]["length"] = json!(8);
    clips[0]["notes"]
        .as_array_mut()
        .unwrap()
        .push(next["notes"][0].clone());
    let uncut = render(&serde_json::from_value(reference).unwrap(), None);
    let boundary = 8 * 24_000 * 2;
    assert_eq!(&clipped[..boundary], &uncut[..boundary]);
    assert_ne!(clipped[boundary..], uncut[boundary..]);
}
