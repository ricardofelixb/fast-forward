//! Track volume follows song time in live playback.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE};
use ff_engine::live::{LiveEngine, TransportCommand};

const FRAMES_PER_BEAT: usize = 24_000;
const LOOKAHEAD: usize = 48;
const FADE: usize = 480;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn beat(beat: f64) -> Ticks {
    Ticks::try_from(beat).expect("valid test beat")
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("live automation"));
    edit(&mut doc, "track add", &["lead"]);
    doc
}

fn fade(doc: &mut Document) {
    edit(doc, "automation set", &["t1", "volume", "0", "0"]);
    edit(doc, "automation set", &["t1", "volume", "32", "-60"]);
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    for block in audio.chunks_mut(514) {
        engine.process(block);
    }
    audio
}

fn check_render(from: u16, to: u16, start: &str) {
    let mut doc = song();
    edit(&mut doc, "clip add", &["t1", start, "4"]);
    edit(&mut doc, "note add", &["t1", "C4", start, "2"]);
    edit(&mut doc, "track volume", &["t1", "-12"]);
    edit(&mut doc, "track pan", &["t1", "-0.4"]);
    fade(&mut doc);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    if from != 0 {
        input.transport(TransportCommand::Seek(beat(f64::from(from))));
    }
    input.transport(TransportCommand::Play);
    let frames = usize::from(to - from) * FRAMES_PER_BEAT;
    let mut offline = Render::range(
        doc.project(),
        beat(f64::from(from)),
        Some(beat(f64::from(to))),
        Some(0.0),
        SAMPLE_RATE,
    );
    let mut expected = vec![0.0; frames * 2];
    assert_eq!(offline.read(&mut expected), frames);
    assert!(expected.iter().any(|sample| sample.abs() > 0.001));
    let live = run(&mut engine, frames + LOOKAHEAD);
    let error = live[LOOKAHEAD * 2..]
        .iter()
        .zip(expected)
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0, f32::max);
    assert!(error < 1e-6, "largest live/render difference: {error}");
}

#[test]
fn playing_from_zero_matches_four_bars_of_render() {
    check_render(0, 16, "0");
}

#[test]
fn seeking_before_a_clip_matches_the_same_render_range() {
    check_render(12, 28, "16");
}

#[test]
fn live_eq_lane_edit_matches_the_offline_sweep() {
    let mut doc = song();
    edit(&mut doc, "patch new", &["sine"]);
    edit(&mut doc, "block add", &["sine", "osc"]);
    edit(&mut doc, "block set", &["sine", "osc1.wave", "sine"]);
    edit(&mut doc, "cable add", &["sine", "osc1.out", "out.in"]);
    edit(&mut doc, "track patch", &["t1", "sine"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(
        &mut doc,
        "track insert eq",
        &[
            "t1",
            "i1",
            "1",
            "--shape",
            "high_pass",
            "--slope",
            "24",
            "--frequency-hz",
            "40",
        ],
    );
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let target = "i1.band1.frequency";
    edit(&mut doc, "automation set", &["t1", target, "0", "40"]);
    edit(&mut doc, "automation set", &["t1", target, "6", "4000"]);
    input.update(doc.project());
    input.transport(TransportCommand::Play);

    let frames = 8 * FRAMES_PER_BEAT;
    let mut render = Render::range(
        doc.project(),
        Ticks::ZERO,
        Some(beat(8.0)),
        Some(0.0),
        SAMPLE_RATE,
    );
    let mut expected = vec![0.0; frames * 2];
    assert_eq!(render.read(&mut expected), frames);
    let live = run(&mut engine, frames + LOOKAHEAD);
    assert_eq!(live[LOOKAHEAD * 2..], expected);
    assert!(peak(&expected[..FRAMES_PER_BEAT * 2]) > 0.01);
    assert!(peak(&expected[7 * FRAMES_PER_BEAT * 2..]) < 0.001);
}

#[test]
fn each_loop_pass_uses_the_same_part_of_the_fade() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "4", "1"]);
    edit(&mut doc, "loop set", &["4", "8"]);
    edit(&mut doc, "loop on", &[]);
    fade(&mut doc);
    let mut dry = Render::range(
        doc.project(),
        beat(4.0),
        Some(beat(8.0)),
        Some(0.0),
        SAMPLE_RATE,
    );
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Seek(beat(4.0)));
    input.transport(TransportCommand::Play);
    let cycle = 4 * FRAMES_PER_BEAT;
    let audio = run(&mut engine, cycle * 3 + LOOKAHEAD);
    let passes = &audio[LOOKAHEAD * 2..];
    let mut expected = vec![0.0; cycle * 2];
    assert_eq!(dry.read(&mut expected), cycle);
    assert!(expected.iter().any(|sample| sample.abs() > 0.01));
    assert_eq!(passes[..cycle * 2], expected);
    assert_eq!(passes[..cycle * 2], passes[cycle * 4..]);
}

fn check_constant_ramp(actual: &[f32], dry: &[f32], from: f32, to: f32) {
    let error = actual
        .iter()
        .zip(dry)
        .enumerate()
        .skip(LOOKAHEAD * 2)
        .map(|(i, (actual, dry))| {
            let step = (i / 2 + 1 - LOOKAHEAD).min(FADE);
            let gain = from + (to - from) * step as f32 / FADE as f32;
            (actual - dry * gain).abs()
        })
        .fold(0.0, f32::max);
    assert!(error < 1e-6, "largest ramp error: {error}");
}

fn peak(audio: &[f32]) -> f32 {
    audio.iter().map(|sample| sample.abs()).fold(0.0, f32::max)
}

fn check_level(actual: &[f32], dry: &[f32], expected_db: f32, tolerance_db: f32) {
    assert!(peak(dry) > 0.01);
    let db = 20.0 * (peak(actual) / peak(dry)).log10();
    assert!(
        (db - expected_db).abs() < tolerance_db,
        "{db} dB, expected {expected_db} dB"
    );
}

#[test]
fn stopped_keyboard_uses_the_lane_at_the_playhead() {
    let mut doc = song();
    let (mut dry, mut dry_input) = engine::new(doc.project(), SAMPLE_RATE);
    fade(&mut doc);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let mut keys = input.midi_router();
    let mut dry_keys = dry_input.midi_router();
    input.transport(TransportCommand::Seek(beat(16.0)));
    keys.handle(&[0x90, 60, 100]);
    dry_keys.handle(&[0x90, 60, 100]);
    let frames = 2_400;
    check_level(
        &run(&mut engine, frames),
        &run(&mut dry, frames),
        -30.0,
        0.5,
    );

    input.transport(TransportCommand::Seek(Ticks::ZERO));
    let actual = run(&mut engine, frames);
    let held = run(&mut dry, frames);
    assert!(peak(&held[LOOKAHEAD * 2..]) > 0.01);
    assert!(
        actual[LOOKAHEAD * 2..]
            .iter()
            .zip(&held[LOOKAHEAD * 2..])
            .all(|(actual, held)| actual.to_bits() == held.to_bits()),
        "seeking while stopped changed the held key after the gain settled"
    );
    assert!(!input.status().playing);

    keys.handle(&[0x80, 60, 0]);
    drop(run(&mut engine, 2 * SAMPLE_RATE as usize));
    assert!(peak(&run(&mut engine, frames)) < 1e-8);
}

#[test]
fn changing_tempo_keeps_the_fade_at_the_song_beat() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "16", "1"]);
    let mut dry_doc = Document::new(doc.project().clone());
    fade(&mut doc);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut dry, mut dry_input) = engine::new(dry_doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    dry_input.transport(TransportCommand::Play);
    drop(run(&mut engine, 8 * FRAMES_PER_BEAT));
    drop(run(&mut dry, 8 * FRAMES_PER_BEAT));
    edit(&mut doc, "tempo set", &["60"]);
    edit(&mut dry_doc, "tempo set", &["60"]);
    input.update(doc.project());
    dry_input.update(dry_doc.project());
    drop(run(&mut engine, 16 * FRAMES_PER_BEAT));
    drop(run(&mut dry, 16 * FRAMES_PER_BEAT));
    assert!((input.status().position - 16.0).abs() < 1e-12);
    check_level(&run(&mut engine, 2_400), &run(&mut dry, 2_400), -30.0, 0.1);
}

#[test]
fn editing_and_undoing_a_lane_fades_a_held_note_without_steps() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "24"]);
    let (mut dry, mut dry_input) = engine::new(doc.project(), SAMPLE_RATE);
    let mut fader = Document::new(doc.project().clone());
    edit(&mut fader, "track volume", &["t1", "-30"]);
    let (mut static_edit, mut static_input) = engine::new(fader.project(), SAMPLE_RATE);
    fade(&mut doc);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    for input in [&mut input, &mut static_input, &mut dry_input] {
        input.transport(TransportCommand::Play);
    }
    for engine in [&mut engine, &mut static_edit, &mut dry] {
        drop(run(engine, 16 * FRAMES_PER_BEAT));
    }

    edit(&mut doc, "automation set", &["t1", "volume", "16", "-20"]);
    input.update(doc.project());
    edit(&mut fader, "track volume", &["t1", "-20"]);
    static_input.update(fader.project());
    let actual = run(&mut engine, 2_400);
    let fader_edit = run(&mut static_edit, 2_400);
    let reference = run(&mut dry, 2_400);
    let settled = (FADE + LOOKAHEAD - 1) * 2;
    check_level(&actual[settled..], &reference[settled..], -20.0, 0.5);
    let max_step = |audio: &[f32]| {
        audio
            .windows(3)
            .map(|pair| (pair[2] - pair[0]).abs())
            .fold(0.0, f32::max)
    };
    assert!(max_step(&actual) <= max_step(&fader_edit) + 1e-6);
    // Check every sample of the transition against the same gain move on the
    // fader, allowing for the target lane moving under the ramp.
    for (a, b) in actual[..settled].iter().zip(&fader_edit) {
        assert!((a - b).abs() < 0.000_3);
    }

    assert!(doc.undo().is_ok());
    input.update(doc.project());
    assert!(fader.undo().is_ok());
    static_input.update(fader.project());
    let actual = run(&mut engine, 2_400);
    let fader_undo = run(&mut static_edit, 2_400);
    let reference = run(&mut dry, 2_400);
    check_level(&actual[settled..], &reference[settled..], -30.0, 0.5);
    // The lane had moved slightly since beat 16 before the undo arrived.
    for (a, b) in actual[..settled].iter().zip(&fader_undo) {
        assert!((a - b).abs() < 0.001_4);
    }
}

#[test]
fn adding_and_clearing_a_lane_moves_to_and_from_the_base_fader() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    let (mut dry, mut dry_input) = engine::new(doc.project(), SAMPLE_RATE);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    dry_input.transport(TransportCommand::Play);
    for engine in [&mut engine, &mut dry] {
        drop(run(engine, 12_000));
    }
    let base = 10.0_f32.powf(-6.0 / 20.0);
    for (command, args, from, to) in [
        (
            "automation set",
            &["t1", "volume", "0", "-20"][..],
            base,
            0.1,
        ),
        ("automation clear", &["t1", "volume"][..], 0.1, base),
    ] {
        edit(&mut doc, command, args);
        input.update(doc.project());
        check_constant_ramp(&run(&mut engine, 960), &run(&mut dry, 960), from, to);
    }
}

#[test]
fn opening_a_project_fades_the_changed_lane_from_the_old_playhead() {
    let mut old = song();
    fade(&mut old);
    let (mut engine, mut input) = engine::new(old.project(), SAMPLE_RATE);
    let mut keys = input.midi_router();
    input.transport(TransportCommand::Seek(beat(16.0)));
    engine.process(&mut []);

    let mut new = song();
    let (mut dry, mut dry_input) = engine::new(new.project(), SAMPLE_RATE);
    let mut dry_keys = dry_input.midi_router();
    edit(&mut new, "automation set", &["t1", "volume", "0", "-20"]);
    input.reset(new.project());
    keys.handle(&[0x90, 60, 100]);
    dry_keys.handle(&[0x90, 60, 100]);
    check_constant_ramp(
        &run(&mut engine, 960),
        &run(&mut dry, 960),
        10.0_f32.powf(-30.0 / 20.0),
        0.1,
    );
    assert!(!input.status().playing);
    assert_eq!(input.status().position.to_bits(), 0.0_f64.to_bits());

    edit(&mut new, "track add", &["silent"]);
    for (cmd, track) in [("track mute", "t1"), ("track solo", "t2")] {
        let mut gated = Document::new(new.project().clone());
        edit(&mut gated, cmd, &[track, "on"]);
        let (mut engine, mut input) = engine::new(old.project(), SAMPLE_RATE);
        let mut keys = input.midi_router();
        input.reset(gated.project());
        keys.handle(&[0x90, 60, 100]);
        let audio = run(&mut engine, FADE + LOOKAHEAD);
        assert!(
            audio.iter().all(|&sample| sample == 0.0),
            "{cmd} leaked a keyboard note on open: peak {}",
            peak(&audio)
        );
    }
}

#[test]
fn editing_a_future_breakpoint_does_not_delay_unmute() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    for at in ["0", "16", "32"] {
        edit(&mut doc, "automation set", &["t1", "volume", at, "0"]);
    }
    edit(&mut doc, "track mute", &["t1", "on"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Play);
    }
    for engine in [&mut engine, &mut control] {
        assert_eq!(peak(&run(engine, 12_000)).to_bits(), 0.0_f32.to_bits());
    }

    edit(&mut doc, "track mute", &["t1", "off"]);
    input.update(doc.project());
    control_input.update(doc.project());
    assert_eq!(run(&mut engine, FADE / 2), run(&mut control, FADE / 2));
    edit(&mut doc, "automation set", &["t1", "volume", "32", "-20"]);
    input.update(doc.project());

    let actual = run(&mut engine, FADE + LOOKAHEAD);
    let expected = run(&mut control, FADE + LOOKAHEAD);
    let deadline = (FADE / 2 + LOOKAHEAD - 1) * 2;
    assert!(peak(&expected[deadline..]) > 0.01);
    let error = actual
        .iter()
        .zip(expected)
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0, f32::max);
    assert!(error < 1e-6, "future edit changed the unmute by {error}");
}

#[test]
fn mute_and_solo_gate_an_automated_track() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut doc, "track add", &["silent"]);
    fade(&mut doc);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    for (cmd, args, audible) in [
        ("track mute", ["t1", "on"], false),
        ("track mute", ["t1", "off"], true),
        ("track solo", ["t2", "on"], false),
        ("track solo", ["t2", "off"], true),
    ] {
        edit(&mut doc, cmd, &args);
        input.update(doc.project());
        let actual = run(&mut engine, 2_400);
        let expected = run(&mut control, 2_400);
        let settled = (FADE + LOOKAHEAD) * 2;
        assert!(peak(&expected[settled..]) > 0.01);
        if audible {
            assert_eq!(actual[settled..], expected[settled..]);
        } else {
            assert_eq!(peak(&actual[settled..]).to_bits(), 0.0_f32.to_bits());
        }
    }
}

#[test]
fn a_pan_lane_keeps_the_volume_fades_of_fader_and_lane_edits() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    let mut control = Document::new(doc.project().clone());
    // A centred pan lane has the same gains as the static centre pan.
    edit(&mut doc, "automation set", &["t1", "pan", "0", "0"]);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut reference, mut reference_input) = engine::new(control.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    reference_input.transport(TransportCommand::Play);
    for engine in [&mut engine, &mut reference] {
        drop(run(engine, 12_000));
    }
    for (command, args) in [
        ("track volume", &["t1", "-20"][..]),
        ("automation set", &["t1", "volume", "0", "-3"][..]),
        ("automation enable", &["t1", "volume", "off"][..]),
        ("automation clear", &["t1", "volume"][..]),
    ] {
        edit(&mut doc, command, args);
        input.update(doc.project());
        edit(&mut control, command, args);
        reference_input.update(control.project());
        let actual = run(&mut engine, 2_400);
        let expected = run(&mut reference, 2_400);
        assert!(peak(&expected) > 0.01);
        let error = actual
            .iter()
            .zip(&expected)
            .map(|(actual, expected)| (actual - expected).abs())
            .fold(0.0, f32::max);
        assert!(error < 1e-6, "{command} {args:?} differs by {error}");
    }
}

#[test]
fn moving_return_and_master_eq_lanes_match_the_offline_render() {
    let mut doc = song();
    edit(&mut doc, "note add", &["t1", "C4", "0", "2"]);
    edit(&mut doc, "note add", &["t1", "E4", "4.5", "3"]);
    edit(&mut doc, "return add", &["bus"]);
    edit(&mut doc, "return effect add", &["r1", "eq"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    edit(&mut doc, "master effect add", &["eq"]);
    for (owner, target, from, to) in [
        ("r1", "eq1.mid_gain", "-12", "12"),
        ("master", "eq1.low_gain", "6", "-12"),
    ] {
        edit(&mut doc, "automation set", &[owner, target, "0", from]);
        edit(&mut doc, "automation set", &[owner, target, "6", to]);
    }
    let mut flat = Document::new(doc.project().clone());
    edit(&mut flat, "automation clear", &["r1", "eq1.mid_gain"]);
    edit(&mut flat, "automation clear", &["master", "eq1.low_gain"]);
    let frames = 8 * FRAMES_PER_BEAT;
    let read = |project: &Project| {
        let mut render = Render::range(
            project,
            Ticks::ZERO,
            Some(beat(8.0)),
            Some(0.0),
            SAMPLE_RATE,
        );
        let mut audio = vec![0.0; frames * 2];
        assert_eq!(render.read(&mut audio), frames);
        audio
    };
    let expected = read(doc.project());
    assert_ne!(expected, read(flat.project()));
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    let live = run(&mut engine, frames + LOOKAHEAD);
    assert_eq!(live[LOOKAHEAD * 2..], expected);

    // A seek to an unaligned beat restarts the lanes from that song frame.
    // Live playback does not chase notes, so the next one starts after it.
    let start = beat(4.25);
    let mut render = Render::range(
        doc.project(),
        start,
        Some(beat(6.0)),
        Some(0.0),
        SAMPLE_RATE,
    );
    let frames = 7 * FRAMES_PER_BEAT / 4;
    let mut expected = vec![0.0; frames * 2];
    assert_eq!(render.read(&mut expected), frames);
    let (mut engine, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Seek(start));
    input.transport(TransportCommand::Play);
    let live = run(&mut engine, frames + LOOKAHEAD);
    assert_eq!(live[LOOKAHEAD * 2..], expected);
}
