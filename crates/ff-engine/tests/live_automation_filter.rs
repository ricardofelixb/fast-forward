//! The cutoff sweep follows live song time and stays on the edited track.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, measure};
use ff_engine::live::{LiveEngine, TransportCommand};

const BEAT: usize = SAMPLE_RATE as usize / 2;
const LOOKAHEAD: usize = 48;

fn edit(doc: &mut Document, commands: &[&str]) {
    for command in commands {
        let mut words = command.split_whitespace();
        let name = format!(
            "{} {}",
            words.next().expect("group"),
            words.next().expect("verb")
        );
        doc.execute(Command::parse_text(&name, &words.collect::<Vec<_>>()).expect("test command"))
            .expect("test edit");
    }
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("live cutoff"));
    edit(
        &mut doc,
        &[
            "patch new shared --from init",
            "track add lead --patch shared",
        ],
    );
    doc
}

fn sweep(doc: &mut Document) {
    edit(
        doc,
        &[
            "automation set t1 filter1.cutoff 0 200",
            "automation set t1 filter1.cutoff 32 8000",
        ],
    );
}

fn beat(beat: u16) -> Ticks {
    Ticks::try_from(f64::from(beat)).expect("test beat")
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    for block in audio.chunks_mut(514) {
        engine.process(block);
    }
    audio
}

fn assert_samples(expected: &[f32], actual: &[f32]) {
    assert_eq!(expected.len(), actual.len());
    let error = expected
        .iter()
        .zip(actual)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(error <= 1e-6, "largest sample difference: {error}");
}

#[test]
fn playback_from_zero_and_after_a_seek_matches_the_same_render_frames() {
    for (from, to, start) in [(0, 16, 0), (12, 28, 16)] {
        let mut doc = song();
        edit(
            &mut doc,
            &[
                &format!("clip add t1 {start} 4"),
                "clip loop c1 4",
                &format!("note add t1 C3 {start} 3"),
            ],
        );
        sweep(&mut doc);
        let (mut live, mut input) = engine::new(doc.project(), SAMPLE_RATE);
        input.transport(TransportCommand::Seek(beat(from)));
        input.transport(TransportCommand::Play);
        let frames = usize::from(to - from) * BEAT;
        let mut render = Render::range(
            doc.project(),
            beat(from),
            Some(beat(to)),
            Some(0.0),
            SAMPLE_RATE,
        );
        let mut expected = vec![0.0; frames * 2];
        assert_eq!(render.read(&mut expected), frames);
        assert!(expected.iter().any(|sample| sample.abs() > 0.01));
        assert_samples(
            &expected,
            &run(&mut live, frames + LOOKAHEAD)[LOOKAHEAD * 2..],
        );
    }
}

#[test]
fn wrapping_the_transport_replays_the_same_sweep() {
    let mut doc = song();
    edit(&mut doc, &["note add t1 C3 4 2", "loop set 4 8", "loop on"]);
    sweep(&mut doc);
    let (mut live, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Seek(beat(4)));
    input.transport(TransportCommand::Play);
    let cycle = 4 * BEAT;
    let audio = run(&mut live, 3 * cycle + LOOKAHEAD);
    let passes = &audio[LOOKAHEAD * 2..];
    assert!(passes[..cycle * 2].iter().any(|sample| sample.abs() > 0.01));
    assert_eq!(passes[..cycle * 2], passes[cycle * 4..]);
}

#[test]
fn stopped_keyboard_uses_the_cutoff_at_the_playhead_after_a_tempo_edit() {
    let mut automated = song();
    let mut manual = Document::new(automated.project().clone());
    sweep(&mut automated);
    let midpoint = 200.0 * 40.0_f64.sqrt();
    edit(
        &mut manual,
        &[&format!("block set shared filter1.cutoff {midpoint}")],
    );
    let (mut live, mut input) = engine::new(automated.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(manual.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Seek(beat(16)));
    drop(run(&mut live, 257));
    drop(run(&mut control, 257));
    edit(&mut automated, &["tempo set 60"]);
    input.update(automated.project());
    let mut keys = input.midi_router();
    let mut control_keys = control_input.midi_router();
    keys.handle(&[0x90, 48, 100]);
    control_keys.handle(&[0x90, 48, 100]);
    let actual = run(&mut live, 2_400);
    assert!(actual.iter().any(|sample| sample.abs() > 0.01));
    assert_samples(&run(&mut control, 2_400), &actual);
    assert!(!input.status().playing);
}

fn centroid(audio: &[f32]) -> f64 {
    measure(audio, SAMPLE_RATE)
        .centroid_hz
        .expect("audible test note")
}

fn max_step(audio: &[f32]) -> f32 {
    audio
        .as_chunks::<2>()
        .0
        .windows(2)
        .map(|pair| (pair[0][0] - pair[1][0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn editing_and_undoing_a_held_cutoff_uses_the_same_ramp_as_block_set() {
    let mut base = song();
    edit(
        &mut base,
        &["block set shared filter1.cutoff 8000", "note add t1 C3 0 8"],
    );
    let mut automated = Document::new(base.project().clone());
    edit(&mut automated, &["automation set t1 filter1.cutoff 1 8000"]);
    let (mut live, mut input) = engine::new(automated.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(base.project(), SAMPLE_RATE);
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Play);
    }
    let before = run(&mut live, BEAT);
    assert_samples(&run(&mut control, BEAT), &before);

    edit(&mut automated, &["automation set t1 filter1.cutoff 1 300"]);
    edit(&mut base, &["block set shared filter1.cutoff 300"]);
    input.update(automated.project());
    control_input.update(base.project());
    let frames = SAMPLE_RATE as usize / 50;
    let dark = run(&mut live, frames);
    let manual = run(&mut control, frames);
    let boundary = [before[before.len() - 2], 0.0, dark[0], 0.0];
    let manual_boundary = [before[before.len() - 2], 0.0, manual[0], 0.0];
    assert!(
        max_step(&dark).max(max_step(&boundary))
            <= max_step(&manual).max(max_step(&manual_boundary)) + 1e-6
    );
    assert_samples(&manual, &dark);
    let settled = (LOOKAHEAD + SAMPLE_RATE as usize / 100) * 2;
    assert!(centroid(&dark[settled..]) < centroid(&before[before.len() - 2 * frames..]) * 0.5);

    // A base edit stays behind the lane, but is revealed when the lane is switched off.
    edit(&mut automated, &["block set shared filter1.cutoff 5000"]);
    input.update(automated.project());
    assert_samples(&run(&mut control, frames), &run(&mut live, frames));
    edit(&mut automated, &["automation enable t1 filter1.cutoff off"]);
    edit(&mut base, &["block set shared filter1.cutoff 5000"]);
    input.update(automated.project());
    control_input.update(base.project());
    let bright = run(&mut live, frames);
    assert_samples(&run(&mut control, frames), &bright);
    assert!(centroid(&bright[settled..]) > centroid(&dark[settled..]) * 2.0);

    automated.undo().unwrap();
    base.undo().unwrap();
    input.update(automated.project());
    control_input.update(base.project());
    assert_samples(&run(&mut control, frames), &run(&mut live, frames));
    automated.undo().unwrap(); // base edit
    automated.undo().unwrap(); // lane edit
    base.undo().unwrap();
    input.update(automated.project());
    control_input.update(base.project());
    let undone = run(&mut live, frames);
    assert_samples(&run(&mut control, frames), &undone);
    assert!(centroid(&undone[settled..]) > centroid(&dark[settled..]) * 2.0);
}

#[test]
fn patch_switch_and_undo_resolve_the_lane_without_touching_the_other_track() {
    let mut doc = song();
    edit(
        &mut doc,
        &[
            "patch new direct",
            "cable add direct note.vel out.in",
            "track add bass --patch shared",
            "track pan t1 -1",
            "track pan t2 1",
            "note add t1 C3 0 8",
            "note add t1 E3 2 1",
            "note add t1 G3 4 1",
            "note add t2 G3 0 8",
        ],
    );
    let dry = doc.project().clone();
    sweep(&mut doc);
    let (mut live, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    let (mut control, mut control_input) = engine::new(&dry, SAMPLE_RATE);
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Play);
    }
    let right = |audio: &[f32]| {
        audio
            .iter()
            .skip(1)
            .step_by(2)
            .map(|x| x.to_bits())
            .collect::<Vec<_>>()
    };
    let first = run(&mut live, BEAT);
    assert_eq!(right(&first), right(&run(&mut control, BEAT)));

    edit(&mut doc, &["track patch t1 direct"]);
    input.update(doc.project());
    // The control has no sweep and assigns the same patch at the same beat.
    let mut dry = Document::new(dry);
    edit(&mut dry, &["track patch t1 direct"]);
    control_input.update(dry.project());
    let changed = run(&mut live, 2 * BEAT);
    let control_audio = run(&mut control, 2 * BEAT);
    assert_eq!(right(&changed), right(&control_audio));
    let settled = (LOOKAHEAD + SAMPLE_RATE as usize / 100) * 2;
    assert_samples(&control_audio[settled..], &changed[settled..]);
    assert!(
        changed[2 * (BEAT + LOOKAHEAD)] > 0.1,
        "direct patch note is audible"
    );

    doc.undo().unwrap();
    input.update(doc.project());
    let restored = run(&mut live, 2 * BEAT);
    assert_eq!(right(&restored), right(&run(&mut control, 2 * BEAT)));
    // The patch swap faded the older held note; compare the next note's onset.
    let mut fresh = Document::new(doc.project().clone());
    edit(&mut fresh, &["note remove n1"]);
    let mut expected = Render::range(
        fresh.project(),
        beat(4),
        Some(beat(5)),
        Some(0.0),
        SAMPLE_RATE,
    );
    let mut samples = vec![0.0; 2 * BEAT];
    assert_eq!(expected.read(&mut samples), BEAT);
    assert_samples(
        &samples[..(BEAT - LOOKAHEAD) * 2],
        &restored[(BEAT + LOOKAHEAD) * 2..],
    );
}
