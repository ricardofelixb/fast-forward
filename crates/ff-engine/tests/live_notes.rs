//! Play the armed patch without an audio or MIDI device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_engine::live::TransportCommand;

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid command"))
        .expect("valid edit");
}

fn silent(block: &[f32]) -> bool {
    block.iter().all(|sample| sample.abs() < 1e-8)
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
