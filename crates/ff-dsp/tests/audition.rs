//! Listen to audition voices without an audio device.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project};
use ff_dsp::{Audition, Master, Mixer, SAMPLE_RATE, render};

fn audition(project: &Project, name: &str, length: usize, gain: f32) -> Audition {
    Audition::new(
        project.patch(name).expect("factory patch"),
        SAMPLE_RATE,
        60,
        100,
        length,
        gain,
    )
}

fn samples(mixer: &mut Mixer, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    mixer.process(&mut out);
    out
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_preview_sounds_then_retires_once() {
    let project = Project::new("empty");
    let mut mixer = Mixer::live(&project, SAMPLE_RATE);
    assert!(peak(&samples(&mut mixer, 480)) < f32::EPSILON);
    mixer.audition(audition(&project, "warm-pad", 12_000, 1.0));
    assert!(peak(&samples(&mut mixer, 12_000)) > 0.01);
    assert!(mixer.retired_audition().is_none());
    samples(&mut mixer, 96_000);
    assert!(mixer.retired_audition().is_some());
    assert!(mixer.retired_audition().is_none());
    assert!(peak(&samples(&mut mixer, 480)) < f32::EPSILON);
}

#[test]
fn previews_are_repeatable_distinct_and_scaled_by_gain() {
    let project = Project::new("empty");
    let play = |name, gain| {
        let mut mixer = Mixer::live(&project, SAMPLE_RATE);
        mixer.audition(audition(&project, name, 12_000, gain));
        samples(&mut mixer, 12_000)
    };
    let pad = play("warm-pad", 1.0);
    assert_eq!(pad, play("warm-pad", 1.0));
    assert_ne!(pad, play("lead", 1.0));
    assert_eq!(
        pad.iter().map(|sample| sample * 0.5).collect::<Vec<_>>(),
        play("warm-pad", 0.5)
    );
}

#[test]
fn replacing_a_preview_fades_its_contribution_for_ten_ms() {
    let project = Project::new("empty");
    let start = || {
        let mut mixer = Mixer::live(&project, SAMPLE_RATE);
        mixer.audition(audition(&project, "warm-pad", 12_000, 1.0));
        samples(&mut mixer, 4_000);
        mixer
    };
    let mut mix = start();
    let mut old = start();
    let mut new = Mixer::live(&project, SAMPLE_RATE);
    for mixer in [&mut mix, &mut new] {
        mixer.audition(audition(&project, "lead", 12_000, 1.0));
    }
    assert!(!mix.audition_ready());
    let faded = samples(&mut mix, 479);
    assert!(mix.retired_audition().is_none());
    let mut faded = faded;
    faded.extend(samples(&mut mix, 1));
    assert!(mix.retired_audition().is_some());
    assert!(mix.audition_ready());
    let latency = Master::new(project.master(), SAMPLE_RATE).latency();
    faded.extend(samples(&mut mix, latency + 480));
    let dry = samples(&mut new, 960 + latency);
    let prior = samples(&mut old, 480 + latency);
    for (i, (mixed, (dry, prior))) in faded.iter().zip(dry.iter().zip(prior)).enumerate() {
        let step = u16::try_from((i / 2).saturating_sub(latency)).unwrap();
        let expected = dry + prior * f32::from(480 - step) / 480.0;
        assert!((mixed - expected).abs() < 1e-6);
    }
    let end = (480 + latency) * 2;
    assert_eq!(faded[end..], dry[end..]);
}

#[test]
fn release_ends_a_long_preview_early() {
    let project = Project::new("empty");
    let mut mixer = Mixer::live(&project, SAMPLE_RATE);
    mixer.audition(audition(&project, "lead", 10 * 48_000, 1.0));
    assert!(peak(&samples(&mut mixer, 4_800)) > 0.01);
    mixer.release_audition();
    samples(&mut mixer, 48_000);
    assert!(mixer.retired_audition().is_some());
}

#[test]
fn a_mixer_without_an_audition_matches_offline_render() {
    let mut document = Document::new(Project::new("song"));
    for (name, args) in [
        ("track add", &["synth"][..]),
        ("note add", &["t1", "C4", "0", "1"][..]),
    ] {
        document
            .execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let project = document.project();
    let rendered = render(project, None);
    let latency = Master::new(project.master(), SAMPLE_RATE).latency();
    let live = samples(&mut Mixer::new(project), rendered.len() / 2 + latency);
    assert!(live[..latency * 2].iter().all(|&sample| sample == 0.0));
    assert_eq!(live[latency * 2..], rendered);
}
