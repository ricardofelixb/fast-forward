//! Return routing and edits while the transport is playing.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::{SAMPLE_RATE, render};
use ff_engine::live::{EngineInput, LiveEngine, TransportCommand};

const LOOKAHEAD: u16 = 48;
const FADE: u16 = 480;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("live returns"));
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track volume", &["t1", "-12"]);
    doc
}

fn play(doc: &Document) -> (LiveEngine, EngineInput) {
    let (engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    (engine, input)
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    engine.process(&mut audio);
    audio
}

#[test]
fn two_sends_to_one_delay_match_offline_after_live_lookahead() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "note add", &["t2", "G3", "0", "1"]);
    let dry = render(doc.project(), Some(0.25));
    edit(&mut doc, "return add", &["echo", "--effect", "delay"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    edit(&mut doc, "send set", &["t2", "r1", "-3"]);
    let wet = render(doc.project(), Some(0.25));
    assert_ne!(wet, dry);
    let (mut engine, _input) = play(&doc);
    let latency = usize::from(LOOKAHEAD);
    let live = run(&mut engine, wet.len() / 2 + latency);
    assert_eq!(&live[latency * 2..], wet.as_slice());
}

#[test]
fn an_automated_send_matches_offline_and_follows_its_return_when_remapped() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "return add", &["unused"]);
    edit(&mut doc, "return add", &["echo", "--effect", "delay"]);
    edit(&mut doc, "automation set", &["t1", "send.r2", "0", "-60"]);
    edit(&mut doc, "automation set", &["t1", "send.r2", "8", "0"]);
    let wet = render(doc.project(), Some(0.0));
    assert_ne!(wet, dry);
    let (mut engine, mut input) = play(&doc);
    let split = 24_000;
    let latency = usize::from(LOOKAHEAD);
    assert_eq!(
        &run(&mut engine, split + latency)[latency * 2..],
        &wet[..split * 2]
    );
    edit(&mut doc, "return remove", &["r1"]);
    input.update(doc.project());
    assert_eq!(run(&mut engine, wet.len() / 2 - split), wet[split * 2..]);
}

#[test]
fn send_and_return_gain_edits_fade_over_ten_ms() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    let (mut dry, _dry_input) = play(&doc);
    edit(&mut doc, "return add", &["linear", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "0"]);
    let (mut engine, mut input) = play(&doc);
    assert_eq!(run(&mut engine, 8_000), run(&mut dry, 8_000));

    let half = 0.501_187_2;
    let cases = [
        ("send set", &["t1", "r1", "0"][..], [0.0; 2], [1.0; 2]),
        ("send set", &["t1", "r1", "-6"], [1.0; 2], [half; 2]),
        (
            "automation set",
            &["t1", "send.r1", "0", "0"],
            [half; 2],
            [1.0; 2],
        ),
        (
            "automation set",
            &["t1", "send.r1", "0", "-6"],
            [1.0; 2],
            [half; 2],
        ),
        ("send set", &["t1", "r1", "0"], [half; 2], [half; 2]),
        (
            "automation enable",
            &["t1", "send.r1", "off"],
            [half; 2],
            [1.0; 2],
        ),
        ("send set", &["t1", "r1", "-6"], [1.0; 2], [half; 2]),
        ("return volume", &["r1", "-6"], [half; 2], [half * half; 2]),
        (
            "return pan",
            &["r1", "1"],
            [half * half; 2],
            [0.0, half * half * std::f32::consts::SQRT_2],
        ),
        (
            "return mute",
            &["r1", "on"],
            [0.0, half * half * std::f32::consts::SQRT_2],
            [0.0; 2],
        ),
    ];
    for (command, args, start, end) in cases {
        edit(&mut doc, command, args);
        input.update(doc.project());
        let frames = usize::from(LOOKAHEAD + FADE) + 64;
        let actual = run(&mut engine, frames);
        let reference = run(&mut dry, frames);
        assert!(reference.iter().any(|sample| sample.abs() > 0.01));
        let (actual, _) = actual.as_chunks::<2>();
        let (reference, _) = reference.as_chunks::<2>();
        for (i, (actual, dry)) in (1_u16..).zip(actual.iter().zip(reference)) {
            let fraction = f32::from(i.saturating_sub(LOOKAHEAD).min(FADE)) / f32::from(FADE);
            for channel in 0..2 {
                let gain = start[channel] + fraction * (end[channel] - start[channel]);
                let expected = dry[channel] + dry[channel] * gain;
                assert!(
                    (actual[channel] - expected).abs() < 1e-6,
                    "{command}, frame {i}, channel {channel}"
                );
            }
        }
        input.reclaim();
    }
}

#[test]
fn editing_reverb_size_changes_a_ringing_tail_without_resetting_it() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C2", "0", "0.125"]);
    edit(&mut doc, "return add", &["room"]);
    edit(&mut doc, "return effect add", &["r1", "delay"]);
    edit(&mut doc, "return effect bypass", &["r1", "delay1", "on"]);
    edit(
        &mut doc,
        "return effect add",
        &["r1", "clap", "--plugin", "ff.effect"],
    );
    edit(&mut doc, "return effect add", &["r1", "reverb"]);
    edit(&mut doc, "return effect set", &["r1", "reverb1.mix", "1"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let (mut engine, mut input) = play(&doc);
    let (mut control, _control_input) = play(&doc);
    let before = run(&mut engine, 12_000);
    assert_eq!(before, run(&mut control, 12_000));

    edit(
        &mut doc,
        "return effect set",
        &["r1", "reverb1.size", "0.9"],
    );
    input.update(doc.project());
    let audio = run(&mut engine, 4_096);
    let unchanged = run(&mut control, 4_096);
    let boundary = 2 * usize::from(LOOKAHEAD);
    assert_eq!(audio[..boundary], unchanged[..boundary]);
    assert!((audio[boundary] - unchanged[boundary]).abs() < 0.000_1);
    assert!((audio[boundary + 1] - unchanged[boundary + 1]).abs() < 0.000_1);
    assert!(audio[boundary..].iter().any(|sample| sample.abs() > 0.001));
    assert!(
        audio
            .iter()
            .zip(unchanged)
            .any(|(a, b)| (a - b).abs() > 0.001)
    );
}

#[test]
fn layout_edits_keep_other_return_tails_and_remap_sends_in_the_same_buffer() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut doc, "return add", &["unused"]);
    edit(&mut doc, "return add", &["echo", "--effect", "delay"]);
    edit(&mut doc, "return effect set", &["r2", "delay1.mix", "1"]);
    edit(&mut doc, "send set", &["t1", "r2", "0"]);
    let (mut control, _control_input) = play(&doc);
    let (mut engine, mut input) = play(&doc);
    assert_eq!(run(&mut engine, 24_000), run(&mut control, 24_000));
    edit(&mut doc, "return remove", &["r1"]);
    input.update(doc.project());
    assert_eq!(run(&mut engine, 640), run(&mut control, 640));

    edit(&mut doc, "return add", &["parallel"]);
    edit(&mut doc, "send set", &["t1", "r3", "0"]);
    input.update(doc.project());
    let block = run(&mut engine, 640);
    let no_send = run(&mut control, 640);
    let latency = 2 * usize::from(LOOKAHEAD);
    assert_eq!(block[..latency], no_send[..latency]);
    assert!(
        block[latency..]
            .iter()
            .zip(&no_send[latency..])
            .any(|(a, b)| (a - b).abs() > 0.01)
    );

    let (mut parallel, _parallel_input) = play(&doc);
    drop(run(&mut parallel, 25_280));
    edit(&mut doc, "return effect add", &["r3", "drive"]);
    edit(&mut doc, "return effect set", &["r3", "drive1.amount", "1"]);
    let (mut with_drive, _with_drive_input) = play(&doc);
    drop(run(&mut with_drive, 25_280));
    input.update(doc.project());
    let block = run(&mut engine, 640);
    let driven = run(&mut with_drive, 640);
    let clean = run(&mut parallel, 640);
    assert_ne!(clean[latency..], driven[latency..]);
    assert_eq!(block[..latency], clean[..latency]);
    assert_eq!(block[latency..], driven[latency..]);
}
