//! Exercise transport, MIDI capture and undo with a deterministic sample clock.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Note, Project};
use ff_engine::{
    live::{EngineInput, LiveEngine, TransportCommand},
    midi::MidiRouter,
};

struct Take {
    document: Document,
    engine: LiveEngine,
    input: EngineInput,
    midi: MidiRouter,
}

impl Take {
    fn new(looping: bool) -> Self {
        Self::with_kit(looping, false)
    }

    fn with_kit(looping: bool, kit: bool) -> Self {
        let mut document = Document::new(Project::new("take"));
        for name in ["lead", "bass"] {
            document
                .execute(Command::TrackAdd {
                    name: Some(name.into()),
                    patch: None,
                    audio: false,
                    position: None,
                })
                .expect("track added");
        }
        document
            .execute(Command::TempoSet { bpm: 120.0 })
            .expect("tempo set");
        if looping {
            for (name, args) in [("loop set", &["0", "4"][..]), ("loop on", &[])] {
                document
                    .execute(Command::parse_text(name, args).expect("loop command"))
                    .expect("loop set");
            }
        }
        if kit {
            for (name, args) in [
                ("kit new", &["beats"][..]),
                ("kit pad set", &["beats", "60", "sub-bass", "--pitch", "C4"]),
                ("kit pad set", &["beats", "67", "sub-bass", "--pitch", "C4"]),
                ("track patch", &["t1", "beats"]),
            ] {
                document
                    .execute(Command::parse_text(name, args).expect("kit command"))
                    .expect("kit edit");
            }
            if looping {
                document
                    .execute(
                        Command::parse_text("note add", &["t1", "67", "0", "0.125"])
                            .expect("scheduled hit command"),
                    )
                    .expect("scheduled hit on the same play pitch");
            }
        }
        let (engine, mut input) = engine::new(document.project(), 48_000);
        let midi = input.midi_router();
        Self {
            document,
            engine,
            input,
            midi,
        }
    }

    fn frames(&mut self, mut frames: usize) -> bool {
        let mut out = [0.0; 512];
        let mut audible = false;
        while frames > 0 {
            let block = frames.min(256);
            self.engine.process(&mut out[..block * 2]);
            audible |= out[..block * 2].iter().any(|sample| sample.abs() > 1e-6);
            self.input
                .commit_recording(&mut self.document)
                .expect("take commits");
            frames -= block;
        }
        audible
    }

    fn notes(&self) -> Vec<&Note> {
        self.document.project().tracks()[0].notes()
    }
}

#[test]
fn records_block_timing_and_all_notes_share_one_history_step() {
    let mut take = Take::new(false);
    let history = take.document.history_depths().0;
    assert!(take.input.record());
    take.frames(24_000);
    for pitch in [60, 64, 67] {
        take.midi.handle(&[0x90, pitch, 90]);
    }
    take.frames(24_000);
    for pitch in [60, 64, 67] {
        take.midi.handle(&[0x80, pitch, 0]);
    }
    take.frames(256);
    assert_eq!(take.notes(), Vec::<&Note>::new());
    assert!(take.input.record());
    take.frames(256);
    assert!(take.input.status().playing, "ending the take keeps playing");
    assert_eq!(take.notes().len(), 3);
    assert_eq!(take.document.history_depths().0, history + 1);
    let first = &take.notes()[0];
    assert_eq!(first.pitch().midi(), 60);
    assert_eq!(first.vel(), 90);
    assert!((first.start().beats() - 1.0).abs() < 0.02);
    assert!((first.length().beats() - 1.0).abs() < 0.02);
    take.document.undo().unwrap();
    assert_eq!(take.notes(), Vec::<&Note>::new());
    take.document.redo().unwrap();
    assert_eq!(take.notes().len(), 3);
}

#[test]
fn empty_take_is_a_no_op_and_stop_finishes_a_held_key() {
    let mut take = Take::new(false);
    let revision = take.document.revision();
    let history = take.document.history_depths();
    assert!(take.input.record());
    take.frames(256);
    take.input.transport(TransportCommand::Stop);
    take.frames(256);
    assert_eq!(take.document.revision(), revision);
    assert_eq!(take.document.history_depths(), history);

    assert!(take.input.record());
    take.midi.handle(&[0x90, 72, 99]);
    take.frames(24_000);
    let stop = take.input.status().position;
    take.input.transport(TransportCommand::Stop);
    take.frames(256);
    let note = &take.notes()[0];
    assert!((note.start().beats() + note.length().beats() - stop).abs() < 0.002);
    assert!(!take.input.status().playing);
}

#[test]
fn loop_pass_plays_back_and_held_note_ends_at_the_wrap() {
    let mut take = Take::new(true);
    let history = take.document.history_depths().0;
    assert!(take.input.record());
    take.frames(24_000);
    take.midi.handle(&[0x90, 60, 90]);
    take.frames(24_000);
    take.midi.handle(&[0x80, 60, 0]);
    take.frames(24_000);
    take.midi.handle(&[0x90, 67, 90]);
    take.frames(24_000);
    assert_eq!(take.notes().len(), 2);
    let held = &take.notes()[1];
    assert!((held.start().beats() + held.length().beats() - 4.0).abs() < 1e-9);
    take.midi.handle(&[0x80, 67, 0]);
    take.frames(23_000);
    assert!(
        take.frames(2_000),
        "the first pass is audible on the second pass"
    );
    take.midi.handle(&[0x90, 72, 90]);
    take.frames(24_000);
    take.midi.handle(&[0x80, 72, 0]);
    take.frames(47_000);
    assert_eq!(take.notes().len(), 3);
    assert_eq!(take.document.history_depths().0, history + 2);
    take.document.undo().unwrap();
    assert_eq!(take.notes().len(), 2);
    take.document.undo().unwrap();
    assert_eq!(take.notes(), Vec::<&Note>::new());
}

#[test]
fn next_pass_downbeat_sounds_before_the_session_can_publish() {
    let mut take = Take::new(true);
    assert!(take.input.record());
    take.midi.handle(&[0x90, 60, 90]);
    take.frames(512);
    take.midi.handle(&[0x80, 60, 0]);
    // At 120 BPM and 48 kHz, the wrap at frame 96,000 falls 128 frames
    // into the next 256-frame callback. Nothing has committed yet.
    take.frames(95_360);
    assert_eq!(take.notes(), Vec::<&Note>::new());
    let mut out = [0.0; 512];
    let allocations = allocation_counter::measure(|| take.engine.process(&mut out));
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.count_current, 0);
    assert!(out[..256].iter().all(|sample| sample.abs() <= 1e-6));
    assert!(out[256..].iter().any(|sample| sample.abs() > 1e-6));
    assert!(take.input.commit_recording(&mut take.document).unwrap());
    assert_eq!(take.notes().len(), 1);
}

#[test]
fn publishing_the_pass_does_not_cut_or_double_play_previews() {
    assert_preview_adoption(false);
}

#[test]
fn kit_pass_adopts_preview_voices_at_the_same_play_pitch() {
    assert_preview_adoption(true);
}

fn assert_preview_adoption(kit: bool) {
    fn after_wrap(kit: bool) -> Take {
        let mut take = Take::with_kit(true, kit);
        assert!(take.input.record());
        take.midi.handle(&[0x90, 60, 90]);
        take.frames(12_032);
        take.midi.handle(&[0x80, 60, 0]);
        take.midi.handle(&[0x90, 67, 90]);
        take.frames(512);
        take.midi.handle(&[0x80, 67, 0]);
        take.frames(83_328);
        take.engine.process(&mut [0.0; 512]);
        take
    }

    let (mut published, mut delayed) = (after_wrap(kit), after_wrap(kit));
    assert!(
        published
            .input
            .commit_recording(&mut published.document)
            .expect("the test take has room to commit")
    );
    assert_eq!(published.notes().len(), 2 + usize::from(kit));
    assert_eq!(delayed.notes().len(), usize::from(kit));
    // Interleave two held keys with the scheduled hit and downbeat preview.
    // The delayed engine omits key 60 but otherwise hears the same events.
    if kit {
        for midi in [&mut published.midi, &mut delayed.midi] {
            midi.handle(&[0x90, 67, 75]);
        }
        published.midi.handle(&[0x90, 60, 75]);
    }
    let (mut actual, mut reference) = ([0.0_f32; 512], [0.0_f32; 512]);
    let mut later_onset = false;
    for block in 0..56 {
        if kit && block == 4 {
            published.midi.handle(&[0x90, 60, 0]);
        }
        if kit && block == 12 {
            for midi in [&mut published.midi, &mut delayed.midi] {
                midi.handle(&[0x80, 67, 0]);
            }
        }
        let allocations = allocation_counter::measure(|| published.engine.process(&mut actual));
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.count_current, 0);
        delayed.engine.process(&mut reference);
        if kit && block == 3 {
            assert_ne!(actual.map(f32::to_bits), reference.map(f32::to_bits));
        }
        // Once the extra key's 120 ms release ends, adoption must be inaudible
        // and the later preview onset must play once in both engines.
        if !kit || block >= 27 {
            assert_eq!(actual.map(f32::to_bits), reference.map(f32::to_bits));
        }
        if block >= 46 {
            later_onset |= actual.iter().any(|sample| sample.abs() > 1e-6);
        }
    }
    assert!(later_onset);
}

#[test]
fn kit_records_receive_pitch_even_when_the_key_is_unmapped() {
    let mut take = Take::with_kit(false, true);
    assert!(take.input.record());
    take.midi.handle(&[0x90, 61, 90]);
    assert!(!take.frames(512));
    take.midi.handle(&[0x90, 61, 0]);
    take.midi.handle(&[0x90, 67, 90]);
    assert!(take.frames(512));
    take.midi.handle(&[0x80, 67, 0]);
    assert!(take.input.record());
    take.frames(256);
    let pitches: Vec<_> = take
        .notes()
        .iter()
        .map(|note| note.pitch().midi())
        .collect();
    assert_eq!(pitches, [61, 67]);
}

#[test]
fn changing_arm_finishes_the_take_on_the_original_track() {
    let mut take = Take::new(false);
    assert!(take.input.record());
    take.midi.handle(&[0x90, 60, 90]);
    take.frames(256);
    assert!(take.input.arm("t2"));
    take.frames(256);
    assert!(!take.input.recording());
    assert_eq!(take.notes().len(), 1);
    assert_eq!(
        take.document.project().tracks()[1].notes(),
        Vec::<&Note>::new()
    );
}

#[test]
fn a_tap_within_one_block_has_one_tick_of_duration() {
    let mut take = Take::new(false);
    assert!(take.input.record());
    take.midi.handle(&[0x90, 60, 90]);
    take.midi.handle(&[0x90, 60, 0]);
    take.frames(256);
    assert!(take.input.record());
    take.frames(256);
    assert_eq!(take.notes().len(), 1);
    assert!((take.notes()[0].length().beats() - 1.0 / 960.0).abs() < 1e-9);
}
