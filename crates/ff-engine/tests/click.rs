//! The click follows the live sample clock and is not part of a render.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_engine::live::TransportCommand;

#[test]
fn clicks_begin_on_beats_and_the_first_of_every_four_is_accented() {
    let mut document = Document::new(Project::new("click"));
    document.execute(Command::TempoSet { bpm: 120.0 }).unwrap();
    let (mut engine, mut input) = engine::new(document.project(), 48_000);
    input.click(true);
    let mut stopped = [1.0; 512];
    engine.process(&mut stopped);
    assert!(stopped.iter().all(|sample| sample.abs() < 1e-8));
    input.transport(TransportCommand::Play);
    let mut live = vec![0.0; (24_000 * 4 + 960) * 2];
    for block in live.chunks_mut(512) {
        engine.process(block);
    }
    for (i, sample) in live.iter().step_by(2).enumerate() {
        let phase_frame = i % 24_000;
        let expected = if phase_frame < 960 {
            let hz = if (i / 24_000) % 4 == 0 {
                1500.0
            } else {
                1000.0
            };
            (std::f64::consts::TAU * hz * f64::from(u16::try_from(phase_frame).unwrap()) / 48_000.0)
                .sin()
                * 10.0_f64.powf(-12.0 / 20.0)
        } else {
            0.0
        };
        assert!((f64::from(*sample) - expected).abs() < 1e-5, "frame {i}");
    }
    input.click(false);
    engine.process(&mut stopped);
    assert!(stopped.iter().all(|sample| sample.abs() < 1e-8));
}

#[test]
fn click_does_not_change_the_offline_render() {
    let mut document = Document::new(Project::new("render"));
    for (name, args) in [
        ("track add", &[][..]),
        ("note add", &["t1", "C4", "0", "1"]),
    ] {
        document
            .execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let before = ff_dsp::render(document.project(), Some(0.0));
    let (mut engine, mut input) = engine::new(document.project(), 48_000);
    input.click(true);
    input.transport(TransportCommand::Play);
    engine.process(&mut [0.0; 512]);
    let after = ff_dsp::render(document.project(), Some(0.0));
    assert!(
        before
            .iter()
            .zip(after)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}
