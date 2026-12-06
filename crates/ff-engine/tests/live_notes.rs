//! Play the armed patch without an audio or MIDI device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project, Ticks};
use ff_engine::live::TransportCommand;

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid command"))
        .expect("valid edit");
}

fn silent(block: &[f32]) -> bool {
    block.iter().all(|sample| sample.abs() < 1e-8)
}

fn kit() -> Document {
    let mut document = Document::new(Project::new("live kit"));
    edit(&mut document, "kit new", &["beats"]);
    for key in ["36", "38", "40"] {
        edit(
            &mut document,
            "kit pad set",
            &["beats", key, "sub-bass", "--pitch", "C4"],
        );
    }
    edit(&mut document, "track add", &["drums", "--patch", "beats"]);
    document
}

#[test]
fn scheduled_kit_matches_offline_when_one_pad_steals_voices() {
    let mut document = kit();
    edit(&mut document, "note add", &["t1", "38", "0", "2"]);
    for index in 0..19 {
        let start = (f64::from(index) / 64.0).to_string();
        let velocity = (35 + index * 3).to_string();
        edit(
            &mut document,
            "note add",
            &["t1", "36", &start, "0.5", "--vel", &velocity],
        );
    }
    let mut offline = ff_dsp::Mixer::new(document.project());
    let (mut live, mut input) = engine::new(document.project(), 48_000);
    input.transport(TransportCommand::Play);
    let (mut actual, mut expected) = ([0.0; 512], [0.0; 512]);
    let mut audible = false;
    for _ in 0..100 {
        offline.process(&mut expected);
        live.process(&mut actual);
        audible |= !silent(&expected);
        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    }
    assert!(audible);
}

#[test]
fn kit_key_off_leaves_other_sources_at_the_same_play_pitch() {
    let mut document = kit();
    edit(&mut document, "note add", &["t1", "40", "0", "8"]);
    let (mut live, mut input) = engine::new(document.project(), 48_000);
    let (mut control, mut control_input) = engine::new(document.project(), 48_000);
    let mut keys = input.midi_router();
    let mut control_keys = control_input.midi_router();
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Play);
    }
    for midi in [&mut keys, &mut control_keys] {
        midi.handle(&[0x90, 38, 90]);
        midi.handle(&[0x90, 40, 90]);
    }
    keys.handle(&[0x90, 36, 90]);
    let (mut actual, mut expected) = ([0.0; 512], [0.0; 512]);
    live.process(&mut actual);
    control.process(&mut expected);
    assert!(!silent(&expected));
    assert_ne!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    // Retrigger the scheduled note's receive key, then release it in both engines.
    for midi in [&mut keys, &mut control_keys] {
        midi.handle(&[0x90, 40, 80]);
        midi.handle(&[0x90, 40, 0]);
    }
    keys.handle(&[0x80, 36, 0]);
    for _ in 0..120 {
        live.process(&mut actual);
        control.process(&mut expected);
    }
    assert!(!silent(&actual));
    assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    for input in [&mut input, &mut control_input] {
        input.transport(TransportCommand::Seek(Ticks::try_from(1.0).unwrap()));
    }
    for _ in 0..120 {
        live.process(&mut actual);
        control.process(&mut expected);
    }
    assert!(silent(&actual), "seek also releases the second held key");
}

#[test]
fn keys_sound_while_stopped_and_both_off_messages_release_them() {
    let mut project = Document::new(Project::new("live"));
    edit(&mut project, "track add", &["lead"]);
    let (mut engine, mut input) = engine::new(project.project(), 48_000);
    let mut midi = input.midi_router();
    let mut block = [0.0; 512];
    for message in [&[0xb0, 64, 127][..], &[0xe0, 0, 64], &[0x90, 60], &[]] {
        midi.handle(message);
    }
    engine.process(&mut block);
    assert!(silent(&block));
    for off in [[0x80, 60, 127], [0x90, 60, 0]] {
        midi.handle(&[0x90, 60, 90]);
        engine.process(&mut block);
        assert!(!silent(&block));
        assert!(!input.status().playing);
        midi.handle(&off);
        for _ in 0..400 {
            engine.process(&mut block);
        }
        assert!(silent(&block));
    }
}

#[test]
fn held_keys_cross_a_song_loop_wrap_and_still_respond_to_note_off() {
    let mut plain = Document::new(Project::new("live"));
    edit(&mut plain, "track add", &["lead"]);
    for (mut document, key) in [(plain, 60), (kit(), 36)] {
        edit(&mut document, "loop set", &["0", "1"]);
        edit(&mut document, "loop on", &[]);
        let (mut engine, mut input) = engine::new(document.project(), 48_000);
        let mut midi = input.midi_router();
        let mut block = [0.0; 512];
        input.transport(TransportCommand::Play);
        midi.handle(&[0x90, key, 100]);
        for _ in 0..80 {
            engine.process(&mut block);
        }
        assert!(!silent(&block));
        let before_wrap = input.status().position;
        for _ in 0..80 {
            engine.process(&mut block);
        }
        assert!(input.status().position < before_wrap, "the loop wrapped");
        assert!(!silent(&block), "held key {key} fell silent after wrap");
        midi.handle(&[0x80, key, 0]);
        for _ in 0..400 {
            engine.process(&mut block);
        }
        assert!(silent(&block), "note-off did not release key {key}");
    }
}

#[test]
fn arming_moves_the_keyboard_and_releases_the_old_patch() {
    let mut project = Document::new(Project::new("arm"));
    edit(&mut project, "track add", &["lead"]);
    edit(&mut project, "track add", &["bass", "--patch", "sub-bass"]);
    edit(&mut project, "track mute", &["t2", "on"]);
    let (mut engine, mut input) = engine::new(project.project(), 48_000);
    let mut midi = input.midi_router();
    let mut block = [0.0; 512];
    input.transport(TransportCommand::Play);
    midi.handle(&[0x90, 60, 90]);
    engine.process(&mut block);
    assert!(!silent(&block));
    assert!(input.arm("t2"));
    assert!(!input.arm("t3"));
    midi.handle(&[0x90, 64, 90]);
    for _ in 0..400 {
        engine.process(&mut block);
    }
    assert!(
        silent(&block),
        "the old key released and the new track is muted"
    );
    edit(&mut project, "track remove", &["t2"]);
    input.update(project.project());
    assert_eq!(input.armed(), Some("t1"));
    midi.handle(&[0x90, 67, 90]);
    engine.process(&mut block);
    assert!(!silent(&block));
    edit(&mut project, "track remove", &["t1"]);
    input.update(project.project());
    assert_eq!(input.armed(), None);
    midi.handle(&[0x90, 69, 90]);
    engine.process(&mut block);
    // The lookahead still holds 1 ms from the removed track.
    assert!(silent(&block[48 * 2..]));
}

#[test]
fn disconnect_releases_only_keys_without_another_source() {
    let mut project = Document::new(Project::new("disconnect"));
    edit(&mut project, "track add", &["lead"]);
    let (mut engine, mut input) = engine::new(project.project(), 48_000);
    let mut first = input.midi_router();
    let mut second = input.midi_router();
    let mut block = [0.0; 512];
    first.handle(&[0x90, 60, 90]);
    second.handle(&[0x90, 60, 100]);
    engine.process(&mut block);
    drop(second);
    for _ in 0..400 {
        engine.process(&mut block);
    }
    assert!(!silent(&block));
    drop(first);
    for _ in 0..400 {
        engine.process(&mut block);
    }
    assert!(silent(&block));
}
