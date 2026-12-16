//! Device-free playback of CLAP parameter lanes.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/plugin.rs"]
mod plugin;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::Render;
use ff_engine::{execute_edit, live::TransportCommand};

const RATE: u32 = 48_000;
const LOOKAHEAD: usize = 2 * 48;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    execute_edit(
        doc,
        Command::parse_text(name, args).expect("valid edit"),
        None,
    )
    .expect("apply fixture edit");
}

fn song(level: &str) -> Document {
    let mut doc = Document::new(Project::new("Parameter lane"));
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["keys"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    edit(
        &mut doc,
        "note add",
        &["t1", "C4", "0", "32", "--vel", "127"],
    );
    edit(
        &mut doc,
        "automation set",
        &["t1", "param:Level", "0", level],
    );
    doc
}

#[test]
fn the_level_ramp_matches_offline_even_with_unaligned_callbacks() {
    if !plugin::in_fixture("the_level_ramp_matches_offline_even_with_unaligned_callbacks") {
        return;
    }
    let mut doc = song("0");
    edit(&mut doc, "automation set", &["t1", "param:1", "32", "1"]);
    let project = doc.project();
    let mut render = Render::new(project, Some(0.0)).prepare_plugins().unwrap();
    let mut expected = vec![0.0; render.max_frames() * 2];
    assert_eq!(render.try_read(&mut expected).unwrap() * 2, expected.len());
    assert_eq!(expected[0].to_bits(), 0);
    assert!(expected[expected.len() - 2] > 0.99);
    drop(render);

    let (mut live, mut input) = engine::new(project, RATE);
    input.transport(TransportCommand::Play);
    let mut actual = vec![0.0; expected.len() + LOOKAHEAD];
    for chunk in actual.chunks_mut(2 * 257) {
        live.process(chunk);
    }
    assert_eq!(
        actual[LOOKAHEAD..]
            .iter()
            .zip(&expected)
            .position(|(a, b)| a.to_bits() != b.to_bits()),
        None,
    );
}

#[test]
fn one_return_handles_send_throws_with_changing_feedback() {
    if !plugin::in_fixture("one_return_handles_send_throws_with_changing_feedback") {
        return;
    }
    let mut doc = song("1");
    edit(&mut doc, "return add", &["Echo"]);
    edit(
        &mut doc,
        "return effect add",
        &["r1", "clap", "--plugin", "ff.effect"],
    );
    for (beat, feedback, send) in [
        ("0", "0.35", "-60"),
        ("8", "0.55", "0"),
        ("16", "0.35", "-60"),
    ] {
        edit(
            &mut doc,
            "automation set",
            &["r1", "i1.param:Feedback", beat, feedback],
        );
        edit(&mut doc, "automation set", &["t1", "send.r1", beat, send]);
    }
    let project = doc.project();
    let mut render = Render::new(project, Some(0.35)).prepare_plugins().unwrap();
    let mut expected = vec![0.0; render.max_frames() * 2];
    assert_eq!(render.try_read(&mut expected).unwrap() * 2, expected.len());
    drop(render);

    let (mut live, mut input) = engine::new(project, RATE);
    let state = input.effect_state_handle("i1").unwrap().clone();
    input.transport(TransportCommand::Play);
    let mut actual = vec![0.0; expected.len() + LOOKAHEAD];
    for chunk in actual.chunks_mut(2 * 257) {
        live.process(chunk);
    }
    assert_eq!(
        actual[LOOKAHEAD..]
            .iter()
            .zip(&expected)
            .position(|(a, b)| a.to_bits() != b.to_bits()),
        None
    );
    for (beat, feedback) in [(0.0, 0.35_f64), (8.0, 0.55), (16.0, 0.35)] {
        input.transport(TransportCommand::Seek(Ticks::try_from(beat).unwrap()));
        // A seek can land in the middle of the processor's current block.
        live.process(&mut [0.0; 4 * ff_clap::BLOCK_FRAMES]);
        let value = state
            .params()
            .unwrap()
            .into_iter()
            .find(|param| param.id == 1)
            .unwrap()
            .value;
        assert!((value - feedback).abs() < 0.001, "at beat {beat}: {value}");
    }
}

#[test]
fn master_clap_and_native_lanes_change_the_render_and_match_live() {
    if !plugin::in_fixture("master_clap_and_native_lanes_change_the_render_and_match_live") {
        return;
    }
    let mut doc = song("0.2");
    edit(&mut doc, "master effect add", &["delay", "--id", "echo"]);
    edit(
        &mut doc,
        "master effect add",
        &["clap", "--plugin", "ff.effect"],
    );
    let render = |doc: &Document| {
        let mut render = Render::new(doc.project(), Some(0.0))
            .prepare_plugins()
            .expect("fixture plugins");
        let mut samples = vec![0.0; render.max_frames() * 2];
        render.try_read(&mut samples).expect("render fixture");
        samples
    };
    let baseline = render(&doc);
    for (target, level) in [("echo.mix", "1"), ("i1.param:Feedback", "0.75")] {
        edit(&mut doc, "automation set", &["master", target, "0", "0"]);
        edit(&mut doc, "automation set", &["master", target, "16", level]);
    }
    let expected = render(&doc);
    assert!(
        expected
            .iter()
            .zip(&baseline)
            .any(|(after, before)| (after - before).abs() > 0.1)
    );
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let mut actual = vec![0.0; expected.len() + LOOKAHEAD];
    for chunk in actual.chunks_mut(2 * 257) {
        live.process(chunk);
    }
    assert!(
        actual[LOOKAHEAD..]
            .iter()
            .zip(&expected)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

fn echo_song() -> Document {
    let mut doc = song("1");
    edit(
        &mut doc,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    edit(
        &mut doc,
        "automation set",
        &["t1", "i1.param:Feedback", "0", "0"],
    );
    edit(
        &mut doc,
        "automation set",
        &["t1", "i1.param:Feedback", "16", "0.75"],
    );
    doc
}

#[test]
fn the_insert_ramp_matches_offline_even_with_unaligned_callbacks() {
    if !plugin::in_fixture("the_insert_ramp_matches_offline_even_with_unaligned_callbacks") {
        return;
    }
    let doc = echo_song();
    let project = doc.project();
    let mut render = Render::new(project, Some(0.35)).prepare_plugins().unwrap();
    let mut expected = vec![0.0; render.max_frames() * 2];
    assert_eq!(render.try_read(&mut expected).unwrap() * 2, expected.len());
    // The fixture's 100 ms echo is fed by a long held note. High feedback
    // pushes the late wet signal above twice the input level.
    assert!(expected.iter().copied().any(|sample| sample > 2.0));
    drop(render);

    let (mut live, mut input) = engine::new(project, RATE);
    input.transport(TransportCommand::Play);
    let mut actual = vec![0.0; expected.len() + LOOKAHEAD];
    for chunk in actual.chunks_mut(2 * 257) {
        live.process(chunk);
    }
    assert_eq!(
        actual[LOOKAHEAD..]
            .iter()
            .zip(&expected)
            .position(|(a, b)| a.to_bits() != b.to_bits()),
        None
    );
}

#[test]
fn a_bypassed_insert_ignores_seeks_and_resends_when_enabled() {
    if !plugin::in_fixture("a_bypassed_insert_ignores_seeks_and_resends_when_enabled") {
        return;
    }
    let mut doc = echo_song();
    edit(
        &mut doc,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    edit(
        &mut doc,
        "automation set",
        &["t1", "i2.param:Feedback", "0", "0.25"],
    );
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let first = input.effect_state_handle("i1").unwrap().clone();
    let second = input.effect_state_handle("i2").unwrap().clone();
    let feedback = |state: &ff_clap::StateHandle| {
        state
            .params()
            .unwrap()
            .into_iter()
            .find(|param| param.id == 1)
            .unwrap()
            .value
            .to_bits()
    };
    let seek = |beat| TransportCommand::Seek(Ticks::try_from(beat).unwrap());
    let mut block = [0.0; 2 * 64];
    live.process(&mut block);
    assert_eq!(feedback(&first), 0.0_f64.to_bits());
    assert_eq!(feedback(&second), 0.25_f64.to_bits());
    input.transport(seek(8.0));
    live.process(&mut block);
    assert_eq!(feedback(&first), 0.375_f64.to_bits());

    // Queue a bypass during a partial block, with a lane edit for the other insert.
    live.process(&mut block[..34]);
    edit(&mut doc, "track insert bypass", &["t1", "i1", "on"]);
    edit(&mut doc, "track insert move", &["t1", "i2", "1"]);
    edit(
        &mut doc,
        "automation set",
        &["t1", "i2.param:Feedback", "0", "0.125"],
    );
    input.update(doc.project());
    input.transport(seek(16.0));
    live.process(&mut block[..94]);
    live.process(&mut block);
    assert_eq!(feedback(&first), 0.375_f64.to_bits());
    assert_eq!(feedback(&second), 0.125_f64.to_bits());

    edit(&mut doc, "track insert bypass", &["t1", "i1", "off"]);
    input.update(doc.project());
    live.process(&mut block);
    assert_eq!(feedback(&first), 0.75_f64.to_bits());
    assert_eq!(feedback(&second), 0.125_f64.to_bits());

    // Loading a revision must reseed even though the lane did not change.
    edit(&mut doc, "plugin param set", &["i1", "Feedback", "0.125"]);
    input.update(doc.project());
    live.process(&mut block);
    assert_eq!(feedback(&first), 0.75_f64.to_bits());
}

#[test]
fn a_stopped_seek_sends_the_lane_value_to_held_keys() {
    if !plugin::in_fixture("a_stopped_seek_sends_the_lane_value_to_held_keys") {
        return;
    }
    let mut doc = song("0.25");
    edit(&mut doc, "automation set", &["t1", "param:1", "32", "0.75"]);
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let mut midi = input.midi_router();
    midi.handle(&[0x90, 60, 127]);
    let mut block = [0.0; 128];
    live.process(&mut block);
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.25_f32.to_bits());
    input.transport(TransportCommand::Seek(Ticks::try_from(16.0).unwrap()));
    live.process(&mut block);
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.5_f32.to_bits());
    assert_eq!(
        ff_clap::FIXTURE_RESETS.load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}

#[test]
fn editing_and_disabling_the_lane_preserves_sounding_notes() {
    if !plugin::in_fixture("editing_and_disabling_the_lane_preserves_sounding_notes") {
        return;
    }
    let mut doc = song("0.25");
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let mut block = [0.0; 128];
    live.process(&mut block);
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.25_f32.to_bits());
    edit(&mut doc, "automation set", &["t1", "param:1", "0", "0.75"]);
    input.update(doc.project());
    live.process(&mut block);
    assert_eq!(block[0].to_bits(), 0.25_f32.to_bits());
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.75_f32.to_bits());

    // Load a different saved value. The lane must resend even on its flat segment.
    edit(&mut doc, "plugin param set", &["t1", "Level", "0.125"]);
    input.update(doc.project());
    live.process(&mut block);
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.75_f32.to_bits());

    edit(&mut doc, "automation enable", &["t1", "param:1", "off"]);
    edit(&mut doc, "automation set", &["t1", "param:1", "0", "0"]);
    edit(&mut doc, "plugin param set", &["t1", "Level", "0.5"]);
    input.update(doc.project());
    live.process(&mut block);
    assert_eq!(block[LOOKAHEAD].to_bits(), 0.5_f32.to_bits());
    assert_eq!(
        ff_clap::FIXTURE_STOPS.load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}
