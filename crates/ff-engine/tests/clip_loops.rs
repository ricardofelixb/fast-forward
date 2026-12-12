//! Looped clips in the live scheduler, without an audio device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{SAMPLE_RATE, render};
use ff_engine::live::{LiveEngine, TransportCommand};

const PASS_FRAMES: usize = 96_000;
const LOOKAHEAD_FRAMES: usize = 48;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn phrase(length: &str) -> Document {
    let mut doc = Document::new(Project::new("loops"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    edit(&mut doc, "clip loop", &["c1", "4"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", length]);
    doc
}

fn play(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    for chunk in out.chunks_mut(514 * 2) {
        engine.process(chunk);
    }
    out
}

fn audible(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() > 0.01)
}

fn same_samples(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    let mismatch = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(mismatch, None, "index of first sample mismatch");
}

#[test]
fn mixed_clips_match_the_offline_render_bit_for_bit() {
    let mut doc = phrase("1.3");
    for (name, args) in [
        ("tempo set", &["123.4"][..]),
        ("clip add", &["t1", "16", "4"]),
        ("note add", &["t1", "G4", "16.1", "0.77"]),
        ("track add", &["keys", "--patch", "keys"]),
        ("clip add", &["t2", "2.135", "3.75"]),
        ("clip span", &["c3", "9.375"]),
        ("note add", &["t2", "E3", "2.23", "3.59"]),
        ("note add", &["t2", "G3", "4.135", "0.5"]),
    ] {
        edit(&mut doc, name, args);
    }
    let project = doc.project();
    let offline = render(project, Some(1.0));
    let (mut engine, mut input) = engine::new(project, SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    let live = play(&mut engine, offline.len() / 2 + LOOKAHEAD_FRAMES);
    same_samples(&live[LOOKAHEAD_FRAMES * 2..], &offline);
}

#[test]
fn seeking_to_pass_three_plays_the_same_phrase() {
    let doc = phrase("0.5");
    let project = doc.project();
    let offline = render(project, Some(1.0));
    let (mut engine, mut input) = engine::new(project, SAMPLE_RATE);
    input.transport(TransportCommand::Seek(Ticks::try_from(8.0).unwrap()));
    input.transport(TransportCommand::Play);
    assert!(audible(&offline[..PASS_FRAMES * 2]));
    let live = play(&mut engine, PASS_FRAMES + LOOKAHEAD_FRAMES);
    same_samples(&live[LOOKAHEAD_FRAMES * 2..], &offline[..PASS_FRAMES * 2]);
}

#[test]
fn song_loop_wraps_over_two_clip_passes() {
    let mut doc = phrase("0.5");
    edit(&mut doc, "loop set", &["4", "12"]);
    edit(&mut doc, "loop on", &[]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    // Drop the lead-in and the first complete cycle.
    drop(play(&mut engine, PASS_FRAMES * 3));
    let output = play(&mut engine, PASS_FRAMES * 4);
    let cycle = PASS_FRAMES * 4;
    assert!(audible(&output[..cycle / 2]));
    assert!(audible(&output[cycle / 2..cycle]));
    same_samples(&output[..cycle], &output[cycle..]);
}

#[test]
fn lowering_the_count_releases_the_voice_in_the_removed_pass() {
    let mut doc = phrase("3.5");
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Seek(Ticks::try_from(8.0).unwrap()));
    input.transport(TransportCommand::Play);
    assert!(audible(&play(&mut engine, 6_000)));

    edit(&mut doc, "clip loop", &["c1", "2"]);
    input.update(doc.project());
    let release = play(&mut engine, 12_000);
    assert!(audible(&release[..200]));
    assert!(
        release[14_400 + LOOKAHEAD_FRAMES * 2..]
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
}

#[test]
fn raising_the_count_leaves_the_sounding_voice_alone_and_plays_the_extra_pass() {
    let mut doc = phrase("3");
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Seek(Ticks::try_from(12.0).unwrap()));
        input.transport(TransportCommand::Play);
    }
    same_samples(&play(&mut engine, 6_000), &play(&mut control, 6_000));
    edit(&mut doc, "clip loop", &["c1", "8"]);
    input.update(doc.project());
    let left = PASS_FRAMES - 6_000;
    same_samples(&play(&mut engine, left), &play(&mut control, left));
    let live = play(&mut engine, 12_000 + LOOKAHEAD_FRAMES);
    let fifth = &live[LOOKAHEAD_FRAMES * 2..];
    let offline = render(doc.project(), Some(0.0));
    let start = PASS_FRAMES * 4 * 2;
    assert!(audible(fifth));
    same_samples(fifth, &offline[start..start + fifth.len()]);
}
