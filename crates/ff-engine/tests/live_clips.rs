//! Clip edits reconcile live audio without an audio device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::{SAMPLE_RATE, render};
use ff_engine::live::{LiveEngine, TransportCommand};

// Song fixtures use 120 BPM and stereo playback.
const BEAT: usize = SAMPLE_RATE as usize / 2;
const LOOKAHEAD_FRAMES: usize = 48;
const LOOKAHEAD_SAMPLES: usize = LOOKAHEAD_FRAMES * 2;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn phrase(clip_start: &str, note_start: &str) -> Document {
    let mut doc = Document::new(Project::new("clips"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track add", &["keys", "--patch", "keys"]);
    edit(&mut doc, "clip add", &["t1", clip_start, "4"]);
    edit(&mut doc, "note add", &["t1", "C4", note_start, "3"]);
    doc
}

fn play(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut samples = vec![0.0; frames * 2];
    engine.process(&mut samples);
    samples
}

fn assert_same_audio(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    let mismatch = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(mismatch, None, "first sample differing from the render");
}

fn assert_matches_render(engine: &mut LiveEngine, offline: &[f32], from: usize) {
    let expected = &offline[from * 2..];
    assert!(expected.iter().any(|sample| sample.abs() > 0.01));
    let live = play(engine, expected.len() / 2 + LOOKAHEAD_FRAMES);
    assert_same_audio(&live[LOOKAHEAD_SAMPLES..], expected);
}

#[test]
fn moving_an_upcoming_clip_matches_the_edited_offline_render() {
    let mut doc = phrase("4", "5");
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    drop(play(&mut engine, 2 * BEAT));

    edit(&mut doc, "clip move", &["c1", "8"]);
    input.update(doc.project());
    assert_matches_render(&mut engine, &render(doc.project(), None), 2 * BEAT);
}

#[test]
fn moving_a_held_clip_releases_it_and_replays_with_the_destination_patch() {
    for args in [&["c1", "8"][..], &["c1", "8", "--track", "t2"][..]] {
        let mut doc = phrase("0", "1");
        let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
        input.transport(TransportCommand::Play);
        assert!(
            play(&mut engine, 2 * BEAT)
                .iter()
                .any(|sample| sample.abs() > 0.01)
        );

        edit(&mut doc, "clip move", args);
        input.update(doc.project());
        let until_new_start = play(&mut engine, 7 * BEAT);
        assert!(
            until_new_start[..200]
                .iter()
                .any(|sample| sample.abs() > 0.01)
        );
        assert!(
            until_new_start[14_400 + LOOKAHEAD_SAMPLES..]
                .iter()
                .all(|sample| sample.abs() < 1e-9)
        );
        assert_matches_render(&mut engine, &render(doc.project(), None), 9 * BEAT);
    }
}

#[test]
fn muting_a_playing_clip_releases_held_notes_and_skips_later_passes() {
    let mut doc = phrase("0", "1");
    edit(&mut doc, "clip loop", &["c1", "2"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    assert!(
        play(&mut engine, 2 * BEAT)
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );

    edit(&mut doc, "clip mute", &["c1", "on"]);
    input.update(doc.project());
    let after = play(&mut engine, 6 * BEAT);
    assert!(
        after[LOOKAHEAD_SAMPLES..200]
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );
    assert!(
        after[14_400 + LOOKAHEAD_SAMPLES..]
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
    assert!(
        render(doc.project(), None)
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
}

#[test]
fn lengthening_a_clip_does_not_retrigger_a_held_note() {
    let mut doc = phrase("0", "1");
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    drop(play(&mut engine, 2 * BEAT));

    let before = render(doc.project(), None);
    edit(&mut doc, "clip length", &["c1", "8"]);
    input.update(doc.project());
    assert_same_audio(&render(doc.project(), None), &before);
    assert_matches_render(&mut engine, &before, 2 * BEAT);
}

#[test]
fn moving_a_held_note_to_the_playhead_does_not_start_a_second_voice() {
    let mut doc = phrase("0", "1");
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    drop(play(&mut engine, 2 * BEAT));
    let before = render(doc.project(), None);

    edit(&mut doc, "clip move", &["c1", "1"]);
    input.update(doc.project());
    let mut samples = vec![0.0; BEAT + LOOKAHEAD_SAMPLES];
    let allocations = allocation_counter::measure(|| engine.process(&mut samples));
    assert_eq!(allocations.count_total, 0, "allocation in callback");
    assert_eq!(allocations.count_current, 0, "free in callback");
    assert_same_audio(&samples[LOOKAHEAD_SAMPLES..], &before[4 * BEAT..5 * BEAT]);
    let through_new_end = play(&mut engine, 5 * BEAT / 2);
    assert!(
        through_new_end[4 * BEAT..]
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );
}
