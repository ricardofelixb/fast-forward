//! Listen to edits and releases without using an audio device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::SAMPLE_RATE;
use ff_engine::live::{LiveEngine, TransportCommand};

const LOOKAHEAD_FRAMES: usize = 48;
const LOOKAHEAD_SAMPLES: usize = LOOKAHEAD_FRAMES * 2;

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut output = vec![0.0; frames * 2];
    engine.process(&mut output);
    output
}

fn max_step(samples: &[f32]) -> f32 {
    samples
        .as_chunks::<2>()
        .0
        .windows(2)
        .fold(0.0, |max, pair| max.max((pair[1][0] - pair[0][0]).abs()))
}

#[test]
fn lowering_cutoff_darkens_a_held_note_in_ten_ms_without_a_click() {
    let mut document = Document::new(Project::new("cutoff"));
    edit(&mut document, "patch new", &["live", "--from", "init"]);
    edit(&mut document, "track add", &["lead", "--patch", "live"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "8"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(document.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    let before = run(&mut engine, 12_000);
    drop(run(&mut control, 12_000));
    edit(
        &mut document,
        "block set",
        &["live", "filter1.cutoff", "600"],
    );
    input.update(document.project());
    let edited = run(&mut engine, 960);
    let unchanged = run(&mut control, 960);
    let boundary = [before[before.len() - 2], 0.0, edited[0], 0.0];
    let late = &edited[960..];
    assert!(late.iter().any(|sample| sample.abs() > 0.01));
    assert!(max_step(late) < max_step(&unchanged[960..]) * 0.25);
    assert!(max_step(&edited).max(max_step(&boundary)) <= max_step(&unchanged));
}

#[test]
fn notes_added_ahead_start_on_time_and_removal_or_stop_releases_them() {
    let mut document = Document::new(Project::new("notes"));
    edit(&mut document, "track add", &["lead"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    assert!(
        run(&mut engine, 24_000)
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
    edit(&mut document, "note add", &["t1", "C4", "3", "8"]);
    input.update(document.project());
    assert!(
        run(&mut engine, 48_000)
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
    assert!(
        run(&mut engine, 6_000)
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );
    edit(&mut document, "note remove", &["n1"]);
    input.update(document.project());
    assert_releases(&mut engine);

    edit(&mut document, "note add", &["t1", "E4", "4", "8"]);
    input.update(document.project());
    assert!(
        run(&mut engine, 36_000)
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );
    input.transport(TransportCommand::Stop);
    assert_releases(&mut engine);
}

fn assert_releases(engine: &mut LiveEngine) {
    let output = run(engine, 7_201 + LOOKAHEAD_FRAMES);
    let release = &output[LOOKAHEAD_SAMPLES..];
    assert!(release[..100].iter().any(|sample| sample.abs() > 0.01));
    assert!(release[14_400..].iter().all(|sample| sample.abs() < 1e-9));
}

#[test]
fn moving_a_sounding_note_ahead_releases_it_before_the_new_start() {
    let mut document = Document::new(Project::new("moved note"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "4"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    drop(run(&mut engine, 24_000));

    edit(
        &mut document,
        "note set",
        &["n1", "--start", "2", "--pitch", "C5"],
    );
    input.update(document.project());
    let until_new_start = run(&mut engine, 24_000);
    assert!(
        until_new_start[..200]
            .iter()
            .any(|sample| sample.abs() > 0.01)
    );

    let rendered = ff_dsp::render(document.project(), None);
    let new_note = run(&mut engine, 48_000 + LOOKAHEAD_FRAMES);
    let (before_onset, new_note) = new_note.split_at(LOOKAHEAD_SAMPLES);
    assert!(before_onset.iter().all(|sample| sample.abs() < 1e-9));
    assert!(new_note.iter().any(|sample| sample.abs() > 0.01));
    assert!(
        new_note
            .iter()
            .zip(&rendered[96_000..192_000])
            .all(|(live, offline)| live.to_bits() == offline.to_bits()),
        "the moved note must sound alone at its new start"
    );
    assert!(
        until_new_start[14_400 + LOOKAHEAD_SAMPLES..]
            .iter()
            .all(|sample| sample.abs() < 1e-9)
    );
}

#[test]
fn editing_a_held_pad_does_not_retrigger_it_or_move_the_schedule() {
    let mut document = Document::new(Project::new("held pad"));
    edit(&mut document, "patch new", &["direct"]);
    edit(
        &mut document,
        "cable add",
        &["direct", "note.vel", "out.in"],
    );
    edit(&mut document, "kit new", &["beats"]);
    for key in ["36", "38"] {
        edit(&mut document, "kit pad set", &["beats", key, "direct"]);
    }
    edit(&mut document, "track add", &["kit", "--patch", "beats"]);
    edit(&mut document, "note add", &["t1", "38", "0.125", "1"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    let mut midi = input.midi_router();
    input.transport(TransportCommand::Play);
    midi.handle(&[0x90, 36, 100]);
    assert!(run(&mut engine, 512)[100] > 0.05);
    edit(&mut document, "kit pad remove", &["beats", "36"]);
    input.update(document.project());
    let replacement = run(&mut engine, 512 + LOOKAHEAD_FRAMES);
    assert!(replacement[LOOKAHEAD_SAMPLES] > 0.05);
    assert!(
        replacement[LOOKAHEAD_SAMPLES + 960..]
            .iter()
            .all(|sample| *sample == 0.0)
    );
    document.undo().unwrap();
    input.update(document.project());
    midi.handle(&[0x80, 36, 0]);
    let before_onset = 3_000 - 512 - 512;
    let next = run(&mut engine, before_onset + LOOKAHEAD_FRAMES + 32);
    assert!(
        next[..(before_onset * 2)]
            .iter()
            .all(|sample| *sample == 0.0)
    );
    // The first two blocks included lookahead; the onset is still at beat 1/8.
    assert!(next[before_onset * 2] > 0.05);
    assert!(input.status().playing);
}

#[test]
fn stop_releases_the_keyboard_in_a_fading_kit() {
    let mut document = Document::new(Project::new("fade"));
    edit(&mut document, "patch new", &["direct"]);
    edit(
        &mut document,
        "cable add",
        &["direct", "note.vel", "out.in"],
    );
    edit(&mut document, "kit new", &["beats"]);
    edit(&mut document, "kit pad set", &["beats", "36", "direct"]);
    edit(&mut document, "track add", &["kit", "--patch", "beats"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    let mut midi = input.midi_router();
    input.transport(TransportCommand::Play);
    midi.handle(&[0x90, 36, 100]);
    assert!(run(&mut engine, 512)[100] > 0.05);
    edit(&mut document, "kit pad remove", &["beats", "36"]);
    input.update(document.project());
    input.transport(TransportCommand::Stop);
    let faded = run(&mut engine, 480);
    assert!(faded[LOOKAHEAD_SAMPLES] > 0.05);
    // Direct voices release in 5 ms. A missed all-notes-off would take 10 ms.
    assert!(
        faded[2 * (240 + LOOKAHEAD_FRAMES)..]
            .iter()
            .all(|sample| *sample == 0.0)
    );
}

#[test]
fn assigning_a_new_patch_fades_only_the_edited_track() {
    let mut document = Document::new(Project::new("patch"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "track add", &["keys", "--patch", "keys"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut document, "note add", &["t2", "G3", "0", "8"]);
    let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(document.project(), SAMPLE_RATE);
    edit(&mut document, "track mute", &["t1"]);
    control_input.update(document.project());
    input.transport(TransportCommand::Play);
    control_input.transport(TransportCommand::Play);
    drop(run(&mut engine, 12_000));
    drop(run(&mut control, 12_000));
    edit(&mut document, "track mute", &["t1", "off"]);
    edit(&mut document, "track patch", &["t1", "sub-bass"]);
    input.update(document.project());
    let faded = run(&mut engine, 960 + LOOKAHEAD_FRAMES);
    let other_track = run(&mut control, 960 + LOOKAHEAD_FRAMES);
    let faded = &faded[LOOKAHEAD_SAMPLES..];
    let other_track = &other_track[LOOKAHEAD_SAMPLES..];
    assert!((faded[0] - other_track[0]).abs() > 0.001);
    assert!(
        faded[960..]
            .iter()
            .zip(&other_track[960..])
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}
