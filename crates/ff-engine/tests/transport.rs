//! Sample-accurate playback without an audio device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::{SAMPLE_RATE, render};
use ff_engine::live::TransportCommand;

fn song(commands: &[(&str, &[&str])]) -> Project {
    let mut document = Document::new(Project::new("transport"));
    for (name, args) in commands {
        document
            .execute(Command::parse_text(name, args).expect("valid test command"))
            .expect("valid test edit");
    }
    document.project().clone()
}

#[test]
fn tempo_changes_leave_the_playhead_in_beats() {
    let mut project = song(&[]);
    let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
    let mut buffer = vec![0.0; SAMPLE_RATE as usize * 2];
    input.transport(TransportCommand::Play);
    engine.process(&mut buffer);
    assert!((input.status().position - 2.0).abs() < 1e-12);

    project = song(&[("tempo set", &["60"])]);
    input.update(&project);
    engine.process(&mut buffer);
    assert!((input.status().position - 3.0).abs() < 1e-12);
}

#[test]
fn tempo_changes_do_not_replay_or_skip_an_onset_at_the_callback_boundary() {
    for (initial, changed, start, boundary) in
        [("120", "300", "0", 1), ("120.012", "60", "1", 23_998)]
    {
        let commands: [(&str, &[&str]); 3] = [
            ("tempo set", &[initial]),
            ("track add", &["lead"]),
            ("note add", &["t1", "C4", start, "8"]),
        ];
        let mut document = Document::new(song(&commands));
        let (mut engine, mut input) = engine::new(document.project(), SAMPLE_RATE);
        let (mut control, mut control_input) = engine::new(document.project(), SAMPLE_RATE);
        let mut before = vec![0.0; boundary * 2];
        input.transport(TransportCommand::Play);
        control_input.transport(TransportCommand::Play);
        engine.process(&mut before);
        control.process(&mut before);

        document
            .execute(Command::parse_text("tempo set", &[changed]).unwrap())
            .unwrap();
        input.update(document.project());
        let mut actual = [0.0; 1024];
        let mut expected = [0.0; 1024];
        engine.process(&mut actual);
        control.process(&mut expected);
        assert!(expected.iter().any(|sample| sample.abs() > 0.01));
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "changing {initial} BPM to {changed} BPM altered the attack"
        );
    }
}

#[test]
fn loop_restarts_the_note_on_the_same_sample_each_time() {
    let project = song(&[
        ("track add", &["lead"]),
        ("note add", &["t1", "C4", "0", "1"]),
        ("loop set", &["0", "4"]),
        ("loop on", &[]),
    ]);
    let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    let cycle = SAMPLE_RATE as usize * 4;
    let mut buffer = vec![0.0; cycle * 3];
    for chunk in buffer.chunks_mut(514) {
        engine.process(chunk);
    }
    assert!(buffer[..cycle].iter().any(|sample| sample.abs() > 0.01));
    assert_eq!(buffer[..cycle], buffer[cycle..cycle * 2]);
    assert_eq!(buffer[..cycle], buffer[cycle * 2..]);
}

#[test]
fn stopped_frames_do_not_expire_the_loop_before_play() {
    let project = song(&[("loop set", &["2", "3"]), ("loop on", &[])]);
    for command in [TransportCommand::Play, TransportCommand::PlayFromMarker] {
        let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
        engine.process(&mut vec![0.0; SAMPLE_RATE as usize * 4]);

        input.transport(command);
        engine.process(&mut vec![0.0; SAMPLE_RATE as usize / 2]);
        let position = input.status().position;
        assert!(
            (position - 0.5).abs() < 1e-12,
            "{command:?} reached {position}"
        );
    }
}

#[test]
fn playback_from_zero_matches_offline_render() {
    let project = song(&[
        ("tempo set", &["123.4"]),
        ("track add", &["keys", "--patch", "keys"]),
        ("track add", &["lead"]),
        ("note add", &["t1", "C4", "0", "3.127"]),
        ("note add", &["t1", "A#4", "1.2333", "2.081"]),
        ("note add", &["t2", "E3", "8", "8"]),
    ]);
    let offline = render(&project, Some(8.0));
    let (mut engine, mut input) = engine::new(&project, SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    let lookahead_samples = 48 * 2;
    let mut buffer = vec![0.0; lookahead_samples + offline.len()];
    for chunk in buffer.chunks_mut(514) {
        engine.process(chunk);
    }
    assert!(
        buffer[..lookahead_samples]
            .iter()
            .all(|sample| sample.to_bits() == 0)
    );
    assert!(
        buffer[lookahead_samples..]
            .iter()
            .zip(&offline)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}
