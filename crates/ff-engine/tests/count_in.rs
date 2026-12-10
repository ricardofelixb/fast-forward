//! Exercise a count-in against a deterministic sample clock.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project, Ticks};
use ff_engine::live::{EngineInput, LiveEngine, TransportCommand};

const RATE: u32 = 48_000;
const BEAT: usize = 24_000;
const START: f64 = 2.5;

fn setup() -> (Document, LiveEngine, EngineInput) {
    let mut doc = Document::new(Project::new("count-in"));
    for (name, args) in [("tempo set", &["120"][..]), ("track add", &["lead"])] {
        doc.execute(Command::parse_text(name, args).expect("valid test command"))
            .expect("valid test edit");
    }
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Seek(
        Ticks::try_from(START).expect("valid start beat"),
    ));
    live.process(&mut [0.0; 2]);
    (doc, live, input)
}

fn audible(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() > 1e-6)
}

#[test]
fn count_in_clicks_four_times_and_starts_playback_inside_the_callback() {
    let (mut doc, mut live, mut input) = setup();
    doc.execute(Command::parse_text("note add", &["t1", "60", "2.5", "1"]).unwrap())
        .unwrap();
    input.update(doc.project());
    input.count_in(true);
    assert!(input.record());
    assert!(input.recording());

    let mut beat = vec![0.0; BEAT * 2];
    for count in 0..4 {
        let samples = if count == 3 {
            &mut beat[..(BEAT - 128) * 2]
        } else {
            &mut beat
        };
        for block in samples.chunks_mut(512) {
            live.process(block);
        }
        assert!(audible(&samples[..1_920]), "click at beat {count}");
        assert!(!audible(&samples[1_920..]), "only the click plays");
        assert!(!input.status().playing);
        assert_eq!(input.status().position.to_bits(), START.to_bits());
    }
    let mut crossing = [0.0; 512];
    live.process(&mut crossing);
    assert!(!audible(&crossing[..256]));
    assert!(
        audible(&crossing[256..]),
        "song begins on the next frame after the bar"
    );
    assert!(input.status().playing);
    assert!((input.status().position - (START + 128.0 / 24_000.0)).abs() < 1e-9);
}

#[test]
fn count_in_ends_at_the_held_position_even_beyond_the_loop_end() {
    let (mut doc, mut live, mut input) = setup();
    for (name, args) in [("loop set", &["0", "2"][..]), ("loop on", &[])] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    input.update(doc.project());
    input.count_in(true);
    assert!(input.record());
    let mut block = [0.0; 512];
    for _ in 0..375 {
        live.process(&mut block);
    }
    assert!(input.status().playing);
    assert_eq!(input.status().position.to_bits(), START.to_bits());
}

#[test]
fn only_notes_played_after_the_count_in_are_recorded() {
    let (mut doc, mut live, mut input) = setup();
    let mut midi = input.midi_router();
    input.count_in(true);
    // The regular click can stay enabled without interfering with the count-in.
    input.click(true);
    assert!(input.record());
    let mut bar = vec![0.0; 4 * BEAT * 2];
    let (first, rest) = bar.split_at_mut(4_096);
    live.process(first);
    midi.handle(&[0x90, 60, 90]);
    let (keys, last) = rest.split_at_mut(512);
    live.process(keys);
    assert!(
        audible(keys),
        "MIDI sounds between clicks during the count-in"
    );
    // Hold the count-in note across the boundary, then release it during the take.
    for block in last.chunks_mut(512) {
        live.process(block);
    }
    assert!(input.status().playing);
    midi.handle(&[0x80, 60, 0]);
    midi.handle(&[0x90, 67, 90]);
    live.process(&mut [0.0; 512]);
    input.transport(TransportCommand::Stop);
    live.process(&mut [0.0; 512]);
    assert!(input.commit_recording(&mut doc).unwrap());
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].pitch().midi(), 67);
    assert_eq!(notes[0].start(), Ticks::try_from(START).unwrap());
}

#[test]
fn stop_or_record_cancels_without_rewinding_or_leaving_a_take() {
    for stop in [true, false] {
        let (mut doc, mut live, mut input) = setup();
        let history = doc.history_depths();
        input.count_in(true);
        assert!(input.record());
        live.process(&mut [0.0; 512]);
        if stop {
            input.transport(TransportCommand::Stop);
        } else {
            assert!(input.record());
        }
        let mut block = [0.0; 512];
        live.process(&mut block);
        assert!(!audible(&block), "cancel silences the current click");
        assert!(!input.recording());
        assert!(!input.status().playing);
        assert_eq!(input.status().position.to_bits(), START.to_bits());
        assert!(!input.commit_recording(&mut doc).unwrap());
        assert_eq!(doc.history_depths(), history);
        assert!(input.record(), "cancel must release the empty take");
    }
}

#[test]
fn records_immediately_if_disabled_or_already_playing() {
    for playing in [false, true] {
        let (mut doc, mut live, mut input) = setup();
        let mut midi = input.midi_router();
        if playing {
            input.count_in(true);
            input.transport(TransportCommand::Play);
            live.process(&mut [0.0; 512]);
        }
        assert!(input.record());
        midi.handle(&[0x90, 60, 90]);
        live.process(&mut [0.0; 512]);
        assert!(input.status().playing);
        input.transport(TransportCommand::Stop);
        live.process(&mut [0.0; 512]);
        assert!(input.commit_recording(&mut doc).unwrap());
        assert_eq!(doc.project().tracks()[0].notes().len(), 1);
    }
}
