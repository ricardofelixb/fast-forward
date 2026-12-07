//! MIDI messages and callback backpressure without a device.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_engine::{
    Session,
    audio::AudioOptions,
    midi::{MidiNote, MidiRouter, parse},
};

#[test]
fn accepts_only_complete_note_messages_on_any_channel() {
    let on = MidiNote {
        pitch: 60,
        velocity: 90,
    };
    let off = MidiNote {
        pitch: 60,
        velocity: 0,
    };
    assert_eq!(parse(&[0x9f, 60, 90]), Some(on));
    assert_eq!(parse(&[0x80, 60, 127]), Some(off));
    assert_eq!(parse(&[0x90, 60, 0]), Some(off));
    for bytes in [
        &[0xb0, 64, 127][..],
        &[0xe0, 0, 64],
        &[0x90, 60],
        &[],
        &[0x90, 128, 64],
        &[0x80, 60, 128],
        &[0x90, 60, 90, 0],
    ] {
        assert_eq!(parse(bytes), None);
    }
}

#[test]
fn a_full_ring_counts_only_dropped_notes() {
    let (mut router, mut notes) = MidiRouter::new(1);
    router.handle(&[0x90, 60, 90]);
    router.handle(&[0xb0, 64, 127]);
    router.handle(&[0x80, 60, 0]);
    assert_eq!(router.dropped(), 1);
    assert_eq!(
        notes.pop().unwrap(),
        MidiNote {
            pitch: 60,
            velocity: 90
        }
    );
    assert!(notes.pop().is_err());
    router.handle(&[0x80, 60, 0]);
    assert_eq!(notes.pop().unwrap().velocity, 0);
}

#[test]
fn the_keyboard_skips_audio_tracks() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::parse_text("track add", &["drums", "--audio"]).unwrap())
        .unwrap();
    let (_engine, input) = engine::new(doc.project(), 48_000);
    assert_eq!(input.armed(), None);
    doc.execute(Command::parse_text("track add", &["lead"]).unwrap())
        .unwrap();
    let (_engine, mut input) = engine::new(doc.project(), 48_000);
    assert_eq!(input.armed(), Some("t2"));
    assert!(!input.arm("t1"));
    assert_eq!(input.armed(), Some("t2"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    let session = Session::start_with_options(
        Some(path),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let command = Command::parse_text("track arm", &["t1"]).unwrap();
    let err = session.execute(command.into()).result.unwrap_err();
    assert_eq!(err.code, "audio_track");
    assert_eq!(err.message, "t1 is an audio track; it holds audio clips.");
    assert_eq!(
        err.hint,
        "Use a note track, or fast-forward track add NAME for a new one."
    );
}
