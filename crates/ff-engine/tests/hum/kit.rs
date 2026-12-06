use ff_core::{Document, Note, Project};
use ff_engine::live::{LiveEngine, TransportCommand};

use super::{Singer, edit, engine, render, tone};

const FRAMES: usize = 2_000;
const KEYS: [u8; 3] = [36, 38, 40];
const LOOP_FRAMES: usize = 24_000; // One beat at 120 BPM and 48 kHz.
const AFTER_PHRASE: usize = LOOP_FRAMES - KEYS.len() * 3 * FRAMES;

fn project_kit() -> Document {
    let mut doc = Document::new(Project::new("hum kit"));
    edit(&mut doc, "kit new", &["beats"]);
    for (receive, patch, wave, play) in [
        ("36", "round", "sine", "E4"),
        ("38", "pulse", "square", "G4"),
    ] {
        edit(&mut doc, "patch new", &[patch]);
        edit(&mut doc, "block add", &[patch, "osc"]);
        edit(&mut doc, "block set", &[patch, "osc1.wave", wave]);
        edit(&mut doc, "cable add", &[patch, "osc1.out", "out.in"]);
        edit(
            &mut doc,
            "kit pad set",
            &["beats", receive, patch, "--pitch", play],
        );
    }
    edit(&mut doc, "track add", &["kit", "--patch", "beats"]);
    edit(&mut doc, "track add", &["other", "--patch", "round"]);
    doc
}

// Keep the keyboard oracle independent of the detector: each known key goes
// down after the corresponding tone, and up after the following capture rest.
fn perform(output: &mut LiveEngine, mut edge: impl FnMut(u8, bool)) -> [Vec<f32>; 3] {
    KEYS.map(|key| {
        edge(key, true);
        let mut samples = render(output, FRAMES);
        samples.extend(render(output, FRAMES));
        edge(key, false);
        samples.extend(render(output, FRAMES));
        samples
    })
}

fn sense(singer: &mut Singer, key: u8, down: bool) {
    if down {
        singer.sing(&tone(key));
    } else {
        singer.sing(&[0.0; 4096]);
    }
}

fn audible(samples: &[f32]) -> bool {
    samples.iter().any(|sample| sample.abs() > 1e-6)
}

fn onsets(samples: &[f32]) -> usize {
    // Every 200-frame block spans at least one cycle of either pad.
    let mut sounding = false;
    samples
        .chunks(200 * 2)
        .filter(|block| {
            let was_sounding = sounding;
            sounding = audible(block);
            sounding && !was_sounding
        })
        .count()
}

fn assert_samples(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    if let Some(index) = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.to_bits() != b.to_bits())
    {
        assert_eq!(
            actual[index].to_bits(),
            expected[index].to_bits(),
            "sample {index}: {} against {}",
            actual[index],
            expected[index]
        );
    }
}

#[test]
fn hum_kit_render_matches_keys_and_leaves_unmapped_pitch_silent() {
    let doc = project_kit();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let (mut reference, mut keyboard) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    let mut midi = keyboard.midi_router();
    output.process(&mut []);

    let actual = perform(&mut output, |key, down| sense(&mut singer, key, down));
    let expected = perform(&mut reference, |key, down| {
        midi.handle(&[0x90, key, if down { 100 } else { 0 }]);
    });
    for (samples, baseline) in actual.iter().zip(&expected) {
        assert_samples(samples, baseline);
        assert!(
            !audible(&samples[samples.len() - 400..]),
            "pad did not release"
        );
    }
    assert_eq!(actual.each_ref().map(|samples| onsets(samples)), [1, 1, 0]);
    assert_eq!(
        expected.each_ref().map(|samples| onsets(samples)),
        [1, 1, 0]
    );
    assert!(
        !audible(&actual[2]),
        "unmapped 40 sounded after the tails cleared"
    );
    assert_ne!(actual[0], actual[1], "the two pads must sound different");
}

fn record_keyboard_pass(doc: &mut Document) {
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    assert!(input.record());
    drop(perform(&mut output, |key, down| {
        midi.handle(&[0x90, key, if down { 100 } else { 0 }]);
    }));
    drop(render(&mut output, AFTER_PHRASE));
    assert!(input.commit_recording(doc).expect("keyboard pass commits"));
}

#[test]
fn hum_kit_take_preserves_receive_notes_through_wrap_commit_and_undo() {
    const BEFORE_WRAP: usize = 128;
    const AFTER_WRAP: usize = 400;
    const NO_NOTES: [&Note; 0] = [];

    let mut doc = project_kit();
    edit(&mut doc, "tempo set", &["120"]);
    edit(&mut doc, "loop set", &["0", "1"]);
    edit(&mut doc, "loop on", &[]);
    let history = doc.history_depths().0;
    let mut key_doc = Document::new(doc.project().clone());
    record_keyboard_pass(&mut key_doc);

    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    assert!(input.record());
    output.process(&mut []);
    drop(perform(&mut output, |key, down| {
        sense(&mut singer, key, down);
    }));
    assert!(!audible(&render(&mut output, AFTER_PHRASE - BEFORE_WRAP)));
    let across = render(&mut output, BEFORE_WRAP + AFTER_WRAP);
    let (tail, preview) = across.split_at(BEFORE_WRAP * 2);
    assert!(!audible(tail));
    assert!(
        audible(preview),
        "the downbeat sounds before publishing the pass"
    );
    assert_eq!(doc.project().tracks()[0].notes(), NO_NOTES);

    assert!(input.commit_recording(&mut doc).unwrap());
    assert_eq!(doc.history_depths().0, history + 1);
    let notes = doc.project().tracks()[0].notes();
    let pitches_and_velocities: Vec<_> = notes
        .iter()
        .map(|note| (note.pitch().midi(), note.vel()))
        .collect();
    assert_eq!(pitches_and_velocities, [(36, 100), (38, 100), (40, 100)]);
    assert_eq!(notes, key_doc.project().tracks()[0].notes());

    // Play the keyboard take from its stored beats without any pending previews.
    let (mut reference, mut keyboard) = engine::new(key_doc.project(), 48_000);
    keyboard.transport(TransportCommand::Play);
    let replay = render(&mut reference, LOOP_FRAMES);
    assert_eq!(onsets(&replay), 2);
    let (downbeat, rest) = replay.split_at(AFTER_WRAP * 2);
    assert_samples(preview, downbeat);
    // Publishing mid-note must neither restart the downbeat nor double later hits.
    assert_samples(&render(&mut output, LOOP_FRAMES - AFTER_WRAP), rest);
    assert_samples(&render(&mut output, LOOP_FRAMES), &replay);

    assert!(input.record()); // End the still-armed, empty pass.
    output.process(&mut []);
    assert!(!input.commit_recording(&mut doc).unwrap());
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks()[0].notes(), NO_NOTES);
    input.update(doc.project());
    assert!(
        !audible(&render(&mut output, LOOP_FRAMES)),
        "the undone pass must stop replaying"
    );

    singer.sing(&tone(36));
    assert!(
        audible(&render(&mut output, FRAMES)),
        "pad is held before disarm"
    );
    // Arming the other track disarms the kit without deleting it or sending a note off.
    assert!(input.arm("t2"));
    drop(render(&mut output, FRAMES)); // Let the ordinary voice release finish.
    assert!(
        !audible(&render(&mut output, FRAMES)),
        "the disarmed pad is still sounding"
    );
}
