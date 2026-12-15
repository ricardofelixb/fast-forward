//! Master edits take effect without restarting the live mixer.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;

use ff_core::{Command, Document, Project};
use ff_engine::live::{LiveEngine, TransportCommand};

const RATE: u32 = 48_000;
const LATENCY: usize = 48;
const FADE: u16 = 480;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn steady_note(velocity: &str, volume: &str) -> Document {
    let mut doc = Document::new(Project::new("steady note"));
    edit(&mut doc, "patch new", &["direct"]);
    edit(&mut doc, "cable add", &["direct", "note.vel", "out.in"]);
    edit(&mut doc, "track add", &["lead", "--patch", "direct"]);
    edit(&mut doc, "track volume", &["t1", volume]);
    edit(
        &mut doc,
        "note add",
        &["t1", "C4", "0", "8", "--vel", velocity],
    );
    doc
}

fn run(engine: &mut LiveEngine, frames: usize) -> Vec<f32> {
    let mut audio = vec![0.0; frames * 2];
    engine.process(&mut audio);
    audio
}

#[test]
fn master_volume_fades_over_ten_ms_after_the_lookahead() {
    let mut doc = steady_note("64", "0");
    let (mut engine, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let source = run(&mut engine, 240)[478];
    assert!(source > 0.1 && source < 0.8);
    edit(&mut doc, "master volume", &["-12"]);
    input.update(doc.project());
    let audio = run(&mut engine, LATENCY + usize::from(FADE) + 2);
    let target = 10.0_f32.powf(-12.0 / 20.0);
    for (i, frame) in (1_u16..).zip(audio.as_chunks::<2>().0) {
        let step = i.saturating_sub(48).min(FADE);
        let gain = 1.0 + (target - 1.0) * f32::from(step) / f32::from(FADE);
        assert!((frame[0] - source * gain).abs() < 1e-6, "frame {i}");
    }
}

#[test]
fn limiter_drive_ramps_live_and_bypass_skips_it_even_in_the_delay() {
    let mut doc = steady_note("64", "-12");
    let (mut engine, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let source = run(&mut engine, 240)[478];
    assert!(source > 0.0);
    let target = 10.0_f32.powf(6.0 / 20.0);
    for args in [&["--gain-db", "6"][..], &["on"]] {
        edit(&mut doc, "master limiter", args);
        input.update(doc.project());
        let audio = run(&mut engine, LATENCY + usize::from(FADE) + 2);
        for (i, frame) in (1_u16..).zip(audio.as_chunks::<2>().0) {
            let step = i.saturating_sub(48).min(FADE);
            let gain = 1.0 + (target - 1.0) * f32::from(step) / f32::from(FADE);
            assert!(
                (frame[0] - source * gain).abs() < 1e-6,
                "{args:?}, frame {i}: got {}, expected {}",
                frame[0],
                source * gain
            );
        }
        edit(&mut doc, "master limiter", &["off"]);
        input.update(doc.project());
        assert!(
            run(&mut engine, LATENCY * 2)
                .iter()
                .all(|sample| (*sample - source).abs() < 1e-6)
        );
    }
}

#[test]
fn live_drive_edits_keep_the_true_peak_ceiling_and_ramp_smoothly() {
    let mut doc = steady_note("127", "0");
    edit(&mut doc, "master limiter", &["off"]);
    let (mut engine, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let mut audio = run(&mut engine, 240);
    let raw = audio[478];
    for (args, frames) in [
        (&["on", "--gain-db", "12"][..], 960),
        (&["--gain-db", "0"], 24_000),
        (&["off"], 240),
    ] {
        edit(&mut doc, "master limiter", args);
        input.update(doc.project());
        let mut block = vec![0.0; frames * 2];
        let count = allocation_counter::measure(|| engine.process(&mut block));
        assert_eq!(count.count_total, 0, "{args:?}");
        audio.extend(block);
    }
    let peak = ff_dsp::measure(&audio, RATE).true_peak_dbtp.unwrap();
    assert!(peak <= -1.0, "{peak} dBTP");
    let driven = audio[2 * (240 + 900)];
    assert!(driven > raw && driven < raw * 3.9);
    assert!((audio[audio.len() - 2] - raw).abs() < 0.005);
    for frames in audio[240 * 2 - 2..].windows(4).step_by(2) {
        assert!((frames[0] - frames[2]).abs() < 0.01, "{frames:?}");
    }
}

#[test]
fn bypass_releases_gradually_during_limiting() {
    let mut doc = steady_note("127", "6");
    for pitch in ["E4", "G4"] {
        edit(
            &mut doc,
            "note add",
            &["t1", pitch, "0", "8", "--vel", "127"],
        );
    }
    for (volume, drive) in [("6", "0"), ("6", "18"), ("-12", "18")] {
        edit(&mut doc, "track volume", &["t1", volume]);
        edit(&mut doc, "master limiter", &["on", "--gain-db", drive]);
        let (mut engine, mut input) = engine::new(doc.project(), RATE);
        input.transport(TransportCommand::Play);
        let audio = run(&mut engine, 240);
        let limited = f64::from(audio[478]);
        // The buffer ends mid-note, not at a zero-padded render boundary.
        assert!(limited <= 10.0_f64.powf(-1.0 / 20.0));
        edit(&mut doc, "master limiter", &["off"]);
        let (mut control, mut control_input) = engine::new(doc.project(), RATE);
        control_input.transport(TransportCommand::Play);
        let raw = f64::from(run(&mut control, 240)[478]);
        let start = limited.min(raw);
        input.update(doc.project());
        let audio = run(&mut engine, 24_000);
        for (i, frame) in (1..).zip(audio.as_chunks::<2>().0) {
            let expected = raw - (raw - start) * (-f64::from(i) / 4_800.0).exp();
            assert!(
                (f64::from(frame[0]) - expected).abs() < 1e-6,
                "volume {volume}, drive {drive}, frame {i}: got {}, expected {expected}",
                frame[0]
            );
        }
    }
}
