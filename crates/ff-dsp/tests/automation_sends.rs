//! Send automation in offline wet-only renders.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn return_audio(doc: &Document) -> Vec<f32> {
    let mut render = Render::return_range(
        doc.project(),
        "r1",
        Ticks::ZERO,
        Some(Ticks::try_from(8.0).expect("valid beat")),
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("return exists")
    .prepare_plugins()
    .expect("native return prepares");
    // The default song tempo is 120 BPM: one interleaved second per beat.
    let mut audio = vec![0.0; 8 * SAMPLE_RATE as usize];
    assert_eq!(render.read(&mut audio), audio.len() / 2);
    audio
}

#[test]
fn a_lane_can_feed_a_return_on_its_own_and_disable_to_the_base_send() {
    let mut doc = Document::new(Project::new("send automation"));
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("track volume", &["t1", "-12"]),
        ("note add", &["t1", "C4", "0", "8"]),
        ("return add", &["linear", "--effect", "drive"]),
        ("return effect set", &["r1", "drive1.amount", "0"]),
        ("automation set", &["t1", "send.r1", "0", "-60"]),
        ("automation set", &["t1", "send.r1", "8", "0"]),
    ] {
        edit(&mut doc, name, args);
    }
    let automated = return_audio(&doc);
    let peak = |audio: &[f32]| audio.iter().map(|x| x.abs()).fold(0.0, f32::max);
    let beat = SAMPLE_RATE as usize;
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    assert!(
        return_audio(&doc) == automated,
        "the lane replaces the send"
    );
    edit(&mut doc, "automation enable", &["t1", "send.r1", "off"]);
    let base = return_audio(&doc);
    edit(&mut doc, "automation clear", &["t1", "send.r1"]);
    assert_eq!(base, return_audio(&doc));
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let unity = return_audio(&doc);
    let difference = |from: usize, to: usize| {
        20.0 * (peak(&automated[from..to]) / peak(&unity[from..to])).log10()
    };
    assert!(difference(0, beat) < -50.0);
    let last = difference(7 * beat, 8 * beat);
    assert!(last.abs() < 0.5, "last beat is {last} dB below unity");
}
