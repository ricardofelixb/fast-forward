//! Live strip peaks and offline return isolation.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, MeterBank, MeterFrame, Mixer, Render, SAMPLE_RATE, live_changes, render};

fn compare_paths(bank: &MeterBank, frame: &mut MeterFrame) {
    bank.read_into(frame);
    let reading = bank.read();
    assert_eq!(frame.strips().count(), reading.strips.len());
    for strip in reading.strips.iter().chain([&reading.master]) {
        assert_eq!(
            frame.level(&strip.id).map(f32::to_bits),
            [strip.left.to_bits(), strip.right.to_bits()]
        );
    }
    assert_eq!(
        frame.visible_reduction().map(f32::to_bits),
        reading.visible_reduction().map(f32::to_bits)
    );
    assert_eq!(frame.active(), reading.active());
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid meter command"))
        .expect("valid meter edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("meters"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    doc
}

#[test]
fn live_peaks_follow_the_fader_pan_and_post_limiter_output() {
    let mut doc = song();
    let mut frame = MeterFrame::default();
    edit(&mut doc, "master volume", &["-3"]);
    for pan in ["0", "-1"] {
        edit(&mut doc, "track pan", &["t1", pan]);
        let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
        mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
        let mut audio = [0.0_f32; 2048];
        mixer.process(&mut audio);
        let bank = MeterBank::default();
        mixer.publish_meters(&bank, audio.len() / 2);
        compare_paths(&bank, &mut frame);
        let reading = bank.read();
        let strip = &reading.strips[0];
        let peak = |channel| {
            audio
                .iter()
                .skip(channel)
                .step_by(2)
                .copied()
                .map(f32::abs)
                .fold(0.0, f32::max)
        };
        assert_eq!(strip.id, "t1");
        assert!(strip.left > 0.0);
        assert_eq!(reading.master.left.to_bits(), peak(0).to_bits());
        assert_eq!(reading.master.right.to_bits(), peak(1).to_bits());
        assert!((strip.left * 10.0_f32.powf(-3.0 / 20.0) - peak(0)).abs() < 1e-6);
        if pan == "0" {
            assert_eq!(strip.left.to_bits(), strip.right.to_bits());
        } else {
            assert_eq!(strip.right.to_bits(), 0);
        }
    }
}

#[test]
fn a_silent_strip_falls_twenty_db_per_second_then_reaches_zero() {
    let mut doc = song();
    let bank = MeterBank::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    let mut audio = vec![0.0; 2 * SAMPLE_RATE as usize];
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    let before = doc.project().clone();
    edit(&mut doc, "track mute", &["t1", "on"]);
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    let mut previous = bank.read().strips[0].left;
    assert!(previous > 0.0);
    for _ in 0..7 {
        mixer.process(&mut audio);
        mixer.publish_meters(&bank, audio.len() / 2);
        let level = bank.read().strips[0].left;
        let next = previous * 0.1;
        if next < 1e-6 {
            assert_eq!(level.to_bits(), 0);
        } else {
            assert!((level / previous - 0.1).abs() < 1e-6);
        }
        assert!(level <= previous);
        previous = level;
    }
    assert_eq!(previous.to_bits(), 0);
}

#[test]
fn moving_strips_keep_their_own_levels_and_vacated_slots_disappear() {
    let mut doc = song();
    for _ in 2..=12 {
        edit(&mut doc, "track add", &["extra"]);
    }
    for _ in 1..=3 {
        edit(&mut doc, "return add", &["room"]);
    }
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    let bank = MeterBank::default();
    let mut frame = MeterFrame::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
    mixer.keyboard(doc.project().tracks()[11].key(), 60, 60);
    mixer.process(&mut [0.0; 2048]);
    mixer.publish_meters(&bank, 1024);
    compare_paths(&bank, &mut frame);
    let reading = bank.read();
    assert!(frame.level("r1")[0] > 0.0);
    assert_ne!(
        frame.level("t1").map(f32::to_bits),
        frame.level("r1").map(f32::to_bits)
    );
    assert_eq!(reading.strips[0].id, "t1");
    assert_eq!(reading.strips[11].id, "t12");
    assert_eq!(reading.strips[14].id, "r3");
    let peak = reading.strips[11].left;
    assert!(peak > 0.0);
    let before = doc.project().clone();
    edit(&mut doc, "track remove", &["t1"]);
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    mixer.publish_meters(&bank, 0);
    compare_paths(&bank, &mut frame);
    assert_eq!(frame.level("t1").map(f32::to_bits), [0; 2]);
    let reading = bank.read();
    assert_eq!(reading.strips.len(), 14);
    assert_eq!(reading.strips[0].id, "t2");
    assert_eq!(reading.strips[0].left.to_bits(), 0);
    assert_eq!(reading.strips[10].id, "t12");
    assert_eq!(reading.strips[10].left.to_bits(), peak.to_bits());
    assert_eq!(reading.strips[13].id, "r3");
}

#[test]
fn return_render_is_the_wet_share_without_the_master() {
    let mut doc = song();
    edit(&mut doc, "master limiter", &["off"]);
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "return add", &["drive", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "1"]);
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    let full = render(doc.project(), Some(0.0));
    edit(&mut doc, "master volume", &["-12"]);
    edit(&mut doc, "master limiter", &["on"]);
    let mut wet = Render::return_range(
        doc.project(),
        "r1",
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .unwrap();
    let mut samples = vec![0.0; full.len()];
    assert_eq!(wet.read(&mut samples) * 2, full.len());
    assert!(samples.iter().any(|sample| sample.abs() > 0.01));
    for ((wet, full), dry) in samples.iter().zip(full).zip(dry) {
        assert!((wet - (full - dry)).abs() < 1e-6);
    }
}
