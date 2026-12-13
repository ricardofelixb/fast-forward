//! Exercise live CLAP input and assignment changes without audio devices.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/plugin.rs"]
mod plugin;

use std::sync::{Arc, atomic::Ordering};

use ff_core::{Command, Document, Project, Ticks};
use ff_engine::live::TransportCommand;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid command"))
        .expect("apply edit");
}

fn saved_gain(doc: &mut Document, track: &str, gain: u8) {
    let source = doc.project().track(track).expect("fixture track").clone();
    let state = [&[0, 255, 128, gain][..], &1.0_f64.to_le_bytes()].concat();
    doc.capture_clap_state(&source, &Arc::from(state));
}

fn keys() -> Document {
    let mut doc = Document::new(Project::new("keys"));
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["keys"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    doc
}

fn silent(frames: &[[f32; 2]]) -> bool {
    frames
        .as_flattened()
        .iter()
        .all(|sample| sample.to_bits() == 0)
}

#[test]
fn stopped_keys_disconnect_and_record_into_editable_notes() {
    if !plugin::in_fixture("stopped_keys_disconnect_and_record_into_editable_notes") {
        return;
    }
    let mut doc = keys();
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 256];
    let velocity = 60.0_f32 / 127.0;
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    assert!(!input.status().playing);
    assert!(silent(&out[..48]));
    assert_eq!(out[48][0].to_bits(), velocity.to_bits());
    midi.handle(&[0x80, 60, 0]);
    live.process(out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (1.0_f32 / 128.0).to_bits());
    assert!(silent(&out[51..]));

    assert!(input.record());
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), velocity.to_bits());
    drop(midi);
    live.process(out[..64].as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (1.0_f32 / 128.0).to_bits());
    assert!(input.record());
    live.process(out.as_flattened_mut());
    assert!(input.commit_recording(&mut doc).unwrap());
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].pitch().midi(), notes[0].vel()), (60, 60));
    input.transport(TransportCommand::Seek(Ticks::ZERO));
    live.process(out.as_flattened_mut());
    assert!(silent(&out[..48]));
    assert!(
        out[48..240]
            .iter()
            .all(|frame| frame[0].to_bits() == velocity.to_bits())
    );
    assert_eq!(out[240][0].to_bits(), (1.0_f32 / 128.0).to_bits());
}

#[test]
fn a_key_tapped_within_one_callback_still_attacks_and_releases() {
    if !plugin::in_fixture("a_key_tapped_within_one_callback_still_attacks_and_releases") {
        return;
    }
    for id in ["ff.fixture", "ff.fixture.midi"] {
        let mut doc = keys();
        edit(&mut doc, "track plugin", &["t1", id]);
        let (mut live, mut input) = engine::new(doc.project(), 48_000);
        let mut midi = input.midi_router();
        let mut out = [[0.0; 2]; 1024];
        midi.handle(&[0x90, 60, 60]);
        midi.handle(&[0x80, 60, 0]);
        live.process(out.as_flattened_mut());
        assert_eq!(out[48][0].to_bits(), (60.0_f32 / 127.0).to_bits(), "{id}");
        assert_eq!(out[49][0].to_bits(), (1.0_f32 / 128.0).to_bits(), "{id}");
        assert!(silent(&out[52..]), "{id}");
    }
}

#[test]
fn loop_preview_adopts_its_gate_without_releasing_a_held_key() {
    if !plugin::in_fixture("loop_preview_adopts_its_gate_without_releasing_a_held_key") {
        return;
    }
    let mut doc = keys();
    edit(&mut doc, "loop set", &["0", "0.016666666666666666"]);
    edit(&mut doc, "loop on", &[]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 256];
    assert!(input.record());
    live.process(out[..96].as_flattened_mut());
    midi.handle(&[0x90, 60, 60]);
    live.process(out[..32].as_flattened_mut());
    midi.handle(&[0x80, 60, 0]);
    live.process(out[..32].as_flattened_mut());
    live.process(out[..96].as_flattened_mut());
    // Preview at tick 4 (frame 64), off at tick 6 (frame 96).
    midi.handle(&[0x90, 60, 30]);
    live.process(out[..80].as_flattened_mut());
    assert!(input.commit_recording(&mut doc).unwrap());
    live.process(out[..128].as_flattened_mut());
    let held = 30.0_f32 / 127.0;
    let both = held + 60.0_f32 / 127.0;
    assert_eq!(out[31][0].to_bits(), held.to_bits());
    assert!(
        out[32..64]
            .iter()
            .all(|frame| frame[0].to_bits() == both.to_bits())
    );
    assert!(
        out[64..]
            .iter()
            .take(64)
            .all(|frame| frame[0].to_bits() == held.to_bits())
    );
}

#[test]
fn midi1_keeps_a_shared_key_until_the_last_owner_releases_it() {
    if !plugin::in_fixture("midi1_keeps_a_shared_key_until_the_last_owner_releases_it") {
        return;
    }
    let mut doc = keys();
    edit(&mut doc, "track plugin", &["t1", "ff.fixture.midi"]);
    edit(
        &mut doc,
        "note add",
        &["t1", "60", "0", "0.016666667", "--vel", "60"],
    );
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 128];
    input.transport(TransportCommand::Play);
    live.process(out.as_flattened_mut());
    midi.handle(&[0x90, 60, 30]);
    for _ in 0..2 {
        live.process(out.as_flattened_mut());
        assert!(
            out.iter()
                .all(|frame| frame[0].to_bits() == (60.0_f32 / 127.0).to_bits())
        );
    }
    midi.handle(&[0x80, 60, 0]);
    live.process(out.as_flattened_mut());
    assert!(silent(&out[51..]));
}

#[test]
fn swaps_follow_track_identity_without_leaking_old_keys() {
    if !plugin::in_fixture("swaps_follow_track_identity_without_leaking_old_keys") {
        return;
    }
    let mut doc = keys();
    doc.undo().unwrap(); // t1 starts native.
    edit(&mut doc, "track add", &["neighbor"]);
    edit(&mut doc, "track plugin", &["t2", "ff.fixture"]);
    edit(&mut doc, "track pan", &["t1", "-1"]);
    edit(&mut doc, "track pan", &["t2", "1"]);
    edit(&mut doc, "track volume", &["t2", "-6"]);
    edit(&mut doc, "note add", &["t2", "67", "0", "8", "--vel", "30"]);
    saved_gain(&mut doc, "t2", 64);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [[0.0; 2]; 600];
    input.transport(TransportCommand::Play);
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    let neighbor = out[599][1].to_bits();
    assert_ne!(neighbor, 0);
    assert!(out.iter().any(|frame| frame[0].abs() > 0.01));

    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    input.update(doc.project());
    midi.handle(&[0x90, 127, 60]); // The old generation must not send this to CLAP.
    live.process(out.as_flattened_mut());
    assert_eq!(ff_clap::fixture_instances(), (2, 0));
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    assert!(out[599][0] > 0.4);

    edit(&mut doc, "track plugin", &["t1", "ff.fixture.midi"]);
    saved_gain(&mut doc, "t1", 120);
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    assert_eq!(out[599][0].to_bits(), 0);
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::fixture_instances(), (3, 0));
    midi.handle(&[0x90, 60, 60]);
    live.process(out.as_flattened_mut());
    input.reclaim();
    assert_eq!(ff_clap::fixture_instances(), (3, 1));
    assert!(out[599][0] > 0.4);

    // Simulate the next layer's positional swap, then reverse it. No command is exposed yet.
    let before = doc.project();
    let mut swapped = before.clone();
    swapped.swap_test_tracks(0, 1);
    let held = out[599][0].to_bits();
    for (project, armed) in [(&swapped, "t2"), (before, "t1")] {
        input.update(project);
        assert_eq!(input.armed(), Some(armed));
        live.process(out.as_flattened_mut());
        input.reclaim();
        assert!(out.iter().all(|frame| frame[0].to_bits() == held));
        assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));
        assert_eq!(ff_clap::fixture_instances(), (3, 1));
    }
    edit(&mut doc, "track mute", &["t1", "on"]);
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    assert_eq!(out[599][0].to_bits(), 0);
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));
    edit(&mut doc, "track mute", &["t1", "off"]);
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    assert!(out[599][0] > 0.4, "mute kept the held gate");
    assert!(input.arm("t2"));
    live.process(out.as_flattened_mut());
    assert_eq!(out[599][0].to_bits(), 0);
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));

    edit(&mut doc, "track patch", &["t1", "factory:init"]);
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 2);
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));
    doc.undo().unwrap();
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    input.reclaim();
    live.process(out.as_flattened_mut());
    assert_eq!(ff_clap::fixture_instances(), (4, 2));
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));

    edit(&mut doc, "track remove", &["t1"]);
    input.update(doc.project());
    live.process(out.as_flattened_mut());
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 3);
    assert!(out.iter().all(|frame| frame[1].to_bits() == neighbor));
    input.reclaim();
    input.transport(TransportCommand::Seek(Ticks::try_from(1.0).unwrap()));
    live.process(out.as_flattened_mut());
    assert_eq!(out[599][1].to_bits(), 0);
    drop(live);
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 4);
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 4);
    assert_eq!(ff_clap::fixture_instances(), (4, 4));
}
