//! Level and articulation checks for original factory voices.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{SAMPLE_RATE, render};

#[path = "../../ff-core/tests/fixtures/factory_voices.rs"]
mod factory_voices;

use factory_voices::EXPECTED;

fn play(reference: &str, pitches: &[u8]) -> Vec<f32> {
    let mut doc = Document::new(Project::new("Factory voice"));
    for command in [
        Command::TempoSet { bpm: 120.0 },
        Command::MasterLimiter { on: Some(false) },
        Command::TrackAdd {
            name: None,
            patch: Some(reference.into()),
            audio: false,
        },
    ] {
        doc.execute(command)
            .unwrap_or_else(|error| panic!("{reference}: {error}"));
    }
    for pitch in pitches {
        doc.execute(Command::NoteAdd {
            track: "t1".into(),
            pitch: pitch.to_string().parse().expect("valid MIDI pitch"),
            start: Ticks::ZERO,
            length: Ticks::try_from(2.0).expect("two beats fit in ticks"),
            vel: 100,
        })
        .expect("the factory note is playable");
    }
    render(doc.project(), Some(2.0))
}

fn rms(samples: impl Iterator<Item = f64>, count: usize) -> f64 {
    (samples.map(|x| x * x).sum::<f64>() / count as f64).sqrt()
}

fn distinct(left: &[f32], right: &[f32]) -> bool {
    assert_eq!(left.len(), right.len());
    let level = |samples: &[f32]| rms(samples.iter().copied().map(f64::from), samples.len());
    let (left_rms, right_rms) = (level(left), level(right));
    assert!(
        left_rms > 0.0 && right_rms > 0.0,
        "comparison requires audible renders"
    );
    let difference = left
        .iter()
        .zip(right)
        .map(|(&a, &b)| f64::from(a) / left_rms - f64::from(b) / right_rms);
    // A 1% relative RMS tolerance also catches near-identical copies.
    rms(difference, left.len()) > 0.01
}

#[test]
fn original_voices_have_usable_levels_and_distinct_renders() {
    for (category, pitch) in [
        ("bass", 36),
        ("lead", 60),
        ("keys", 60),
        ("pluck", 60),
        ("pad", 60),
    ] {
        let mut renders = Vec::<(&str, Vec<f32>)>::new();
        for &(name, _, _) in EXPECTED
            .iter()
            .filter(|(_, group, family)| *group == category && family.is_some())
        {
            let audio = play(&format!("factory:{name}"), &[pitch]);
            assert_eq!(audio.len(), 3 * SAMPLE_RATE as usize * 2, "{name}");
            assert!(audio.iter().all(|x| x.is_finite()), "{name} is not finite");
            let peak = audio.iter().map(|x| x.abs()).fold(0.0, f32::max);
            let dbfs = 20.0 * peak.log10();
            assert!(peak < 1.0, "{name} clips");
            assert!((-18.0..=-3.0).contains(&dbfs), "{name}: {dbfs:.2} dBFS");
            for (other_name, other) in &renders {
                assert!(distinct(&audio, other), "{name} duplicates {other_name}");
            }
            renders.push((name, audio));
        }
    }
}

#[test]
fn original_keys_articulate_a_c_major_chord() {
    for &(name, _, _) in EXPECTED
        .iter()
        .filter(|(_, category, family)| *category == "keys" && family.is_some())
    {
        let audio = play(&format!("factory:{name}"), &[60, 64, 67]);
        assert!(audio.iter().all(|x| x.is_finite()), "{name} is not finite");
        let peak = audio.iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(
            peak < 1.0 - f32::EPSILON,
            "{name} chord hits the hard ceiling at {peak:.3}"
        );
        let onset = &audio[..SAMPLE_RATE as usize / 5]; // First 100 ms, stereo.
        let onset_rms = rms(onset.iter().copied().map(f64::from), onset.len());
        assert!(
            onset_rms > 0.03,
            "{name} chord starts at {onset_rms:.3} RMS"
        );
    }
}

fn rms_during_hold(audio: &[f32], from_ms: usize, to_ms: usize) -> f64 {
    let samples_per_ms = SAMPLE_RATE as usize * 2 / 1000;
    let window = &audio[from_ms * samples_per_ms..to_ms * samples_per_ms];
    rms(window.iter().copied().map(f64::from), window.len())
}

#[test]
fn original_plucks_decay_while_the_note_is_held() {
    for &(name, _, _) in EXPECTED
        .iter()
        .filter(|(_, category, family)| *category == "pluck" && family.is_some())
    {
        let audio = play(&format!("factory:{name}"), &[60]);
        let early = rms_during_hold(&audio, 0, 300);
        let late = rms_during_hold(&audio, 700, 1000);
        assert!(early > 0.02, "{name} has no clear attack: {early:.3} RMS");
        assert!(late < early * 0.18, "{name} lingers at {:.3}", late / early);
    }
}

#[test]
fn original_pads_are_still_audible_late_in_the_hold() {
    for &(name, _, _) in EXPECTED
        .iter()
        .filter(|(_, category, family)| *category == "pad" && family.is_some())
    {
        let audio = play(&format!("factory:{name}"), &[60]);
        let early = rms_during_hold(&audio, 0, 300);
        let late = rms_during_hold(&audio, 700, 1000);
        assert!(late > 0.03, "{name} fades to {late:.3} RMS");
        assert!(late > early * 0.55, "{name} decays like a pluck");
    }
}

#[test]
fn gain_only_duplicates_fail_the_comparison() {
    let original = play("factory:sub-bass", &[36]);
    let quieter = original.iter().map(|x| x * 0.25).collect::<Vec<_>>();
    assert!(!distinct(&original, &quieter));
    assert!(distinct(&original, &play("factory:lead", &[36])));
}
