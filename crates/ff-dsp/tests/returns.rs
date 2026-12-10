//! Shared returns in offline mixes and dry track renders.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, render};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("returns"));
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track volume", &["t1", "-12"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    doc
}

#[test]
fn two_post_fader_post_pan_sends_share_one_nonlinear_effect() {
    let mut doc = song();
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "track pan", &["t2", "1"]);
    edit(&mut doc, "track volume", &["t2", "-12"]);
    edit(&mut doc, "note add", &["t2", "E4", "0", "1"]);
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "return add", &["drive", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "1"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    edit(&mut doc, "send set", &["t2", "r1", "0"]);
    let wet = render(doc.project(), Some(0.0));
    assert_eq!(dry.len(), wet.len());
    assert!(dry.iter().any(|sample| sample.abs() > 0.01));
    for (&dry, &wet) in dry.iter().zip(&wet) {
        let drive_of_sum = 1.4 * dry / (1.0 + 2.0 * dry * dry).sqrt();
        assert!((wet - (dry + drive_of_sum)).abs() < 1e-6);
    }
}

#[test]
fn no_sends_leave_a_reverb_return_bit_silent() {
    let mut doc = song();
    let before = render(doc.project(), None);
    edit(&mut doc, "return add", &["room", "--effect", "reverb"]);
    let after = render(doc.project(), None);
    assert!(
        before
            .iter()
            .map(|x| x.to_bits())
            .eq(after.iter().map(|x| x.to_bits()))
    );
}

#[test]
fn mute_silences_the_strip_and_its_sends_but_solo_does_not_mute_returns() {
    let mut doc = song();
    let dry = render(doc.project(), None);
    edit(&mut doc, "return add", &["room", "--effect", "reverb"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let wet = render(doc.project(), None);
    assert_ne!(wet, dry);
    edit(&mut doc, "return mute", &["r1", "on"]);
    assert_eq!(render(doc.project(), None), dry);
    edit(&mut doc, "return mute", &["r1", "off"]);
    edit(&mut doc, "track mute", &["t1", "on"]);
    assert!(
        render(doc.project(), None)
            .iter()
            .all(|x| x.abs().to_bits() == 0)
    );
    edit(&mut doc, "track solo", &["t1", "on"]);
    assert_eq!(render(doc.project(), None), wet);
}

#[test]
fn a_reverb_send_extends_the_auto_tail_but_not_a_dry_track_render() {
    let mut doc = song();
    let dry = render(doc.project(), None);
    edit(&mut doc, "return add", &["room", "--effect", "reverb"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let wet = render(doc.project(), None);
    assert!(wet.len() > dry.len());
    assert!(
        wet[dry.len()..]
            .iter()
            .any(|x| x.abs() >= 0.000_031_622_777)
    );

    let mut track =
        Render::track_range(doc.project(), "t1", Ticks::ZERO, None, None, SAMPLE_RATE).unwrap();
    let mut audio = vec![0.0; wet.len()];
    assert_eq!(track.read(&mut audio), dry.len() / 2);
    assert_eq!(audio[..dry.len()], dry);
}

#[test]
fn a_long_quiet_gap_does_not_end_the_render_before_a_return_echo() {
    let mut doc = song();
    let dry = render(doc.project(), None);
    edit(&mut doc, "return add", &["echo", "--effect", "delay"]);
    edit(&mut doc, "return effect set", &["r1", "delay1.time", "2"]);
    edit(
        &mut doc,
        "return effect set",
        &["r1", "delay1.feedback", "0"],
    );
    edit(&mut doc, "return effect set", &["r1", "delay1.mix", "1"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let wet = render(doc.project(), None);
    assert!(wet.len() > 2 * 48_000 * 2);
    assert_eq!(&wet[..dry.len()], dry.as_slice());
    assert!(wet[2 * 48_000 * 2..].iter().any(|x| x.abs() > 0.01));
}

#[test]
fn bypassed_delay_and_clap_pass_the_dry_return_signal_through() {
    let mut doc = song();
    edit(&mut doc, "return add", &["echo"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let dry = render(doc.project(), None);
    assert!(dry.iter().any(|sample| sample.abs() > 0.01));
    edit(&mut doc, "return effect add", &["r1", "delay"]);
    edit(&mut doc, "return effect set", &["r1", "delay1.mix", "1"]);
    assert_ne!(render(doc.project(), None), dry);
    edit(&mut doc, "return effect bypass", &["r1", "delay1", "on"]);
    assert_eq!(render(doc.project(), None), dry);
    edit(
        &mut doc,
        "return effect add",
        &["r1", "clap", "--plugin", "ff.effect"],
    );
    assert_eq!(render(doc.project(), None), dry);
}

#[test]
fn a_minus_six_db_send_delivers_about_half_the_signal() {
    let mut doc = song();
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "return add", &["linear", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "0"]);
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    let wet = render(doc.project(), Some(0.0));
    for (&dry, &wet) in dry.iter().zip(&wet) {
        assert!((wet - dry - dry * 0.501_187_2).abs() < 1e-6);
    }
}
