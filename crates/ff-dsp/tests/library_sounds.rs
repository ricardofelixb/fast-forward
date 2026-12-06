//! Level and articulation checks for original factory voices.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::render;

fn play(reference: &str, pitch: u8) -> Vec<f32> {
    let mut doc = Document::new(Project::new("Factory voice"));
    for command in [
        Command::TempoSet { bpm: 120.0 },
        Command::MasterLimiter { on: Some(false) },
        Command::TrackAdd {
            name: None,
            patch: Some(reference.into()),
            audio: false,
        },
        Command::NoteAdd {
            track: "t1".into(),
            pitch: pitch.to_string().parse().expect("valid MIDI pitch"),
            start: Ticks::ZERO,
            length: Ticks::try_from(2.0).expect("two beats fit in ticks"),
            vel: 100,
        },
    ] {
        doc.execute(command).expect("the factory note is playable");
    }
    render(doc.project(), Some(2.0))
}

fn rms(samples: impl Iterator<Item = f64>, count: usize) -> f64 {
    (samples.map(|x| x * x).sum::<f64>() / count as f64).sqrt()
}

fn distinct(left: &[f32], right: &[f32]) -> bool {
    assert_eq!(left.len(), right.len());
    let difference = left.iter().zip(right).map(|(&a, &b)| f64::from(a - b));
    rms(difference, left.len()) > 0.01
}

#[test]
fn gain_only_duplicates_fail_the_comparison() {
    let original = play("factory:sub-bass", 36);
    let quieter = original.iter().map(|x| x * 0.25).collect::<Vec<_>>();
    assert!(!distinct(&original, &quieter));
}
