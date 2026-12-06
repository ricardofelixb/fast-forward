//! Level and articulation checks for original factory voices.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Audition, Mixer, SAMPLE_RATE, render};

#[path = "../../ff-core/tests/fixtures/factory_voices.rs"]
mod factory_voices;

use factory_voices::{DRUMS, MELODIC};

fn play(reference: &str, pitches: &[u8]) -> Vec<f32> {
    play_notes(
        reference,
        pitches,
        Ticks::try_from(2.0).expect("two beats fit in ticks"),
    )
}

fn play_notes(reference: &str, pitches: &[u8], length: Ticks) -> Vec<f32> {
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
            .expect("the factory voice can be assigned for rendering");
    }
    for pitch in pitches {
        doc.execute(Command::NoteAdd {
            track: "t1".into(),
            pitch: pitch.to_string().parse().expect("valid MIDI pitch"),
            start: Ticks::ZERO,
            length,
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
        for &(name, _, _) in MELODIC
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
    for &(name, _, _) in MELODIC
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
        let onset_rms = rms_window_ms(&audio, 0, 100);
        assert!(
            onset_rms > 0.03,
            "{name} chord starts at {onset_rms:.3} RMS"
        );
    }
}

fn rms_window_ms(audio: &[f32], from_ms: usize, to_ms: usize) -> f64 {
    let samples_per_ms = SAMPLE_RATE as usize * 2 / 1000;
    let window = &audio[from_ms * samples_per_ms..to_ms * samples_per_ms];
    rms(window.iter().copied().map(f64::from), window.len())
}

#[test]
fn original_plucks_decay_while_the_note_is_held() {
    for &(name, _, _) in MELODIC
        .iter()
        .filter(|(_, category, family)| *category == "pluck" && family.is_some())
    {
        let audio = play(&format!("factory:{name}"), &[60]);
        let early = rms_window_ms(&audio, 0, 300);
        let late = rms_window_ms(&audio, 700, 1000);
        assert!(early > 0.02, "{name} has no clear attack: {early:.3} RMS");
        assert!(late < early * 0.18, "{name} lingers at {:.3}", late / early);
    }
}

#[test]
fn original_pads_are_still_audible_late_in_the_hold() {
    for &(name, _, _) in MELODIC
        .iter()
        .filter(|(_, category, family)| *category == "pad" && family.is_some())
    {
        let audio = play(&format!("factory:{name}"), &[60]);
        let early = rms_window_ms(&audio, 0, 300);
        let late = rms_window_ms(&audio, 700, 1000);
        assert!(late > 0.03, "{name} fades to {late:.3} RMS");
        assert!(late > early * 0.55, "{name} decays like a pluck");
    }
}

#[test]
fn original_drums_have_distinct_hits_and_repeat_from_reset() {
    let project = Project::new("Audition reset");
    let gate = Ticks::try_from(0.25).unwrap();
    let hit_samples = SAMPLE_RATE as usize; // 500 ms of stereo audio, including onset.
    let mut hits = Vec::<(&str, Vec<f32>)>::new();
    for &(name, _, pitch) in DRUMS {
        let reference = format!("factory:{name}");
        let (patch, _, policy) = project.resolve_patch(&reference).unwrap();
        let event = policy.note(None, None, None);
        assert_eq!(event.pitch.midi(), pitch, "{name}");
        assert_eq!(event.velocity, 100, "{name}");
        assert_eq!(event.length, gate, "{name}");

        let song = play_notes(&reference, &[pitch], gate);
        let hit = &song[..hit_samples];
        assert!(song.iter().all(|x| x.is_finite()), "{name}");
        let peak = hit.iter().map(|x| x.abs()).fold(0.0, f32::max);
        let dbfs = 20.0 * peak.log10();
        assert!((-18.0..=-3.0).contains(&dbfs), "{name}: {dbfs:.2} dBFS");
        let attack = rms_window_ms(hit, 0, 30);
        let tail = rms_window_ms(hit, 400, 500);
        assert!(attack > 0.02, "{name}: weak onset at {attack:.3} RMS");
        assert!(
            tail < attack * 0.1,
            "{name}: lingering tail at {tail:.3} RMS"
        );
        for (other_name, other) in &hits {
            assert!(distinct(hit, other), "{name} duplicates {other_name}");
        }
        hits.push((name, hit.to_vec()));

        let preview = |note: ff_core::PreviewNote| {
            let mut mixer = Mixer::new(&project);
            mixer.audition(Audition::new(
                patch,
                SAMPLE_RATE,
                note.pitch.midi(),
                note.velocity,
                // 120 BPM is half a second per beat.
                (note.length.beats() * f64::from(SAMPLE_RATE) / 2.0) as usize,
                1.0,
            ));
            let mut samples = vec![0.0; hit_samples];
            mixer.process(&mut samples);
            samples
        };
        let again = policy.note(None, None, None);
        assert_eq!(event, again, "{name}");
        let first = preview(event);
        assert!(
            rms_window_ms(&first, 0, 30) > 0.02,
            "{name} preview is silent"
        );
        assert_eq!(first, preview(again), "{name} preview changed after reset");
    }
    let kick = play_notes("factory:sinking-hide", &[48], gate);
    assert!(
        distinct(&hits[0].1, &kick[..hit_samples]),
        "kick note playback must stay pitched"
    );
}

#[test]
fn gain_only_duplicates_fail_the_comparison() {
    let original = play("factory:sub-bass", &[36]);
    let quieter = original.iter().map(|x| x * 0.25).collect::<Vec<_>>();
    assert!(!distinct(&original, &quieter));
    assert!(distinct(&original, &play("factory:lead", &[36])));
}
