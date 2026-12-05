//! MIDI messages and callback backpressure without a device.
#![forbid(unsafe_code)]

use ff_engine::midi::{MidiNote, MidiRouter, parse};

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
