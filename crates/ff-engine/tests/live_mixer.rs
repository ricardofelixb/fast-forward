//! Stereo strip edits do not restart voices or jump to the new gain.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use std::f32::consts::SQRT_2;

use ff_core::{Command, Document, Project};
use ff_engine::live::{LiveEngine, TransportCommand};

const SAMPLE_RATE: u32 = 48_000;
const FADE: u16 = 480; // 10 ms at 48 kHz.
const LOOKAHEAD: u16 = 48; // 1 ms of live master lookahead.

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("live mixer"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    doc
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    engine.process(&mut audio);
    audio
}

fn check_fade(audio: &[f32], reference: &[f32], start: [f32; 2], target: [f32; 2]) {
    let reference = reference.as_chunks::<2>().0;
    assert!(reference.iter().any(|frame| frame[0].abs() > 0.01));
    assert!(reference.iter().any(|frame| frame[1].abs() > 0.01));
    // Comparing each sample against the unchanged voice and the expected ramp
    // also catches a gain step at the edit boundary or a voice restart.
    for (i, (actual, source)) in (1_u16..).zip(audio.as_chunks::<2>().0.iter().zip(reference)) {
        let step = i.saturating_sub(LOOKAHEAD);
        let fraction = f32::from(step.min(FADE)) / f32::from(FADE);
        for channel in 0..2 {
            let gain = start[channel] + (target[channel] - start[channel]) * fraction;
            let expected = source[channel] * gain;
            assert!(
                (actual[channel] - expected).abs() < 1e-6,
                "frame {i} channel {channel}: {} != {expected}",
                actual[channel]
            );
        }
    }
}

#[test]
fn panning_a_held_note_fades_both_channels_over_ten_ms() {
    let mut doc = song();
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    assert_eq!(run(&mut engine, 12_000), run(&mut control, 12_000));

    edit(&mut doc, "track pan", &["t1", "-1"]);
    input.update(doc.project());
    let frames = usize::from(FADE) * 2;
    check_fade(
        &run(&mut engine, frames),
        &run(&mut control, frames),
        [1.0; 2],
        [SQRT_2, 0.0],
    );
}

#[test]
fn muting_while_raising_the_fader_only_fades_down() {
    let mut doc = song();
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    edit(&mut doc, "track volume", &["t1", "-60"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    drop(run(&mut engine, 12_000));
    drop(run(&mut control, 12_000));

    doc.execute_batch(vec![
        Command::parse_text("track mute", &["t1", "on"]).unwrap(),
        Command::parse_text("track volume", &["t1", "0"]).unwrap(),
    ])
    .unwrap();
    input.update(doc.project());
    let half = usize::from(FADE / 2);
    check_fade(
        &run(&mut engine, half),
        &run(&mut control, half),
        [0.001; 2],
        [0.0; 2],
    );

    edit(&mut doc, "automation set", &["t1", "volume", "0", "-60"]);
    input.update(doc.project());
    let frames = usize::from(FADE) * 2;
    let actual = run(&mut engine, frames);
    let reference = run(&mut control, frames);
    let edited = usize::from(LOOKAHEAD) * 2;
    for (sample, dry) in actual[edited..].iter().zip(&reference[edited..]) {
        assert!(
            sample.abs() <= dry.abs() * 0.0005 + 1e-8,
            "gain rose above the midpoint of the mute fade: {sample} from {dry}"
        );
    }
    let silent = (half + usize::from(LOOKAHEAD)) * 2;
    assert!(actual[silent..].iter().all(|sample| sample.abs() < 1e-8));
}

#[test]
fn solo_overrides_mute_and_fades_unchanged_tracks_out_and_back_in() {
    let mut doc = song();
    edit(&mut doc, "track pan", &["t1", "-1"]);
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "track pan", &["t2", "1"]);
    edit(&mut doc, "note add", &["t2", "G3", "0", "8"]);
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    edit(&mut doc, "track mute", &["t2", "on"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    drop(run(&mut engine, 12_000));
    drop(run(&mut control, 12_000));

    let frames = usize::from(FADE) * 2;
    edit(&mut doc, "track solo", &["t2", "on"]);
    input.update(doc.project());
    check_fade(
        &run(&mut engine, frames),
        &run(&mut control, frames),
        [1.0, 0.0],
        [0.0, 1.0],
    );

    edit(&mut doc, "track solo", &["t2", "off"]);
    input.update(doc.project());
    check_fade(
        &run(&mut engine, frames),
        &run(&mut control, frames),
        [0.0, 1.0],
        [1.0, 0.0],
    );
}
