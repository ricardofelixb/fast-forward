use ff_core::{Document, Project};
use ff_engine::live::LiveEngine;

use super::{Singer, edit, engine, render, tone};

const FRAMES: usize = 2_000;
const KEYS: [u8; 3] = [36, 38, 40];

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
