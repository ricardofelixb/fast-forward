//! Switching a volume lane on a held note uses the usual gain ramp.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_dsp::SAMPLE_RATE;
use ff_engine::live::{LiveEngine, TransportCommand};

const LOOKAHEAD: usize = SAMPLE_RATE as usize / 1_000;
const FADE: usize = SAMPLE_RATE as usize / 100;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    for block in audio.chunks_mut(514) {
        engine.process(block);
    }
    audio
}

#[test]
fn a_held_note_ramps_to_base_and_back_when_toggled_or_undone() {
    let mut doc = Document::new(Project::new("live override"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "8"]);
    let (mut dry, mut dry_input) = engine::new(doc.project(), SAMPLE_RATE);
    edit(&mut doc, "automation set", &["t1", "volume", "0", "-30"]);
    let (mut live, mut input) = engine::new(doc.project(), SAMPLE_RATE);
    input.transport(TransportCommand::Play);
    dry_input.transport(TransportCommand::Play);
    drop(run(&mut live, 12_000));
    drop(run(&mut dry, 12_000));

    let automated = 10.0_f32.powf(-30.0 / 20.0);
    for (on, from, to) in [
        (Some("off"), automated, 1.0),
        (Some("on"), 1.0, automated),
        (Some("off"), automated, 1.0),
        (None, 1.0, automated),
    ] {
        if let Some(on) = on {
            edit(&mut doc, "automation enable", &["t1", "volume", on]);
        } else {
            doc.undo().expect("undo the last off switch");
        }
        input.update(doc.project());
        let actual = run(&mut live, FADE * 2);
        let reference = run(&mut dry, FADE * 2);
        assert!(
            reference[LOOKAHEAD * 2..(LOOKAHEAD + FADE) * 2]
                .iter()
                .any(|sample| sample.abs() > 0.01)
        );
        for (i, (sample, dry)) in actual.into_iter().zip(reference).enumerate() {
            // Output trails the gain ramp by the limiter's lookahead.
            let step = (i / 2 + 1).saturating_sub(LOOKAHEAD).min(FADE);
            let gain = from + (to - from) * step as f32 / FADE as f32;
            assert!(
                (sample - dry * gain).abs() < 1e-6,
                "{on:?} at frame {}: {sample} != {}",
                i / 2,
                dry * gain
            );
        }
    }
}
