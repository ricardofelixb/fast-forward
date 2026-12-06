//! Offline strip automation in song time, across repeated clips and render ranges.
#![forbid(unsafe_code)]

use ff_core::{AutomationScale, Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, render};

const FRAMES_PER_BEAT: usize = SAMPLE_RATE as usize / 2;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("automated repeats"));
    edit(&mut doc, "tempo set", &["120"]);
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "clip add", &["t1", "0", "4"]);
    edit(&mut doc, "clip loop", &["c1", "8"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "4"]);
    doc
}

fn fade(doc: &mut Document) {
    edit(doc, "automation set", &["t1", "volume", "0", "0"]);
    edit(doc, "automation set", &["t1", "volume", "32", "-60"]);
}

fn read(mut render: Render) -> Vec<f32> {
    let mut audio = vec![0.0; render.max_frames() * 2];
    let frames = render.read(&mut audio);
    audio.truncate(frames * 2);
    audio
}

fn assert_samples(expected: &[f32], actual: &[f32], tolerance: f32) {
    assert_eq!(expected.len(), actual.len());
    for (i, (&a, &b)) in expected.iter().zip(actual).enumerate() {
        assert!((a - b).abs() <= tolerance, "sample {i}: {a} != {b}");
    }
}

#[test]
fn one_point_replaces_the_base_volume_including_before_the_point() {
    let mut doc = song();
    edit(&mut doc, "track volume", &["t1", "-12"]);
    let expected = render(doc.project(), None);
    edit(&mut doc, "automation set", &["t1", "volume", "16", "-12"]);
    for base in ["-60", "0", "6"] {
        edit(&mut doc, "track volume", &["t1", base]);
        assert_samples(&expected, &render(doc.project(), None), 1e-6);
    }
}

#[test]
fn the_fade_tracks_project_frames_and_holds_through_release() {
    let mut doc = song();
    let tail = Some(0.25);
    let flat = render(doc.project(), tail);
    fade(&mut doc);
    let faded = render(doc.project(), tail);
    let lane = &doc.project().track("t1").unwrap().automation()[0];
    assert_eq!(flat.len(), faded.len());
    let mut release_samples = 0;
    for (i, (&flat, &faded)) in flat.iter().zip(&faded).enumerate() {
        if flat.abs() <= 1e-3 {
            continue;
        }
        let beat = (i / 2) as f64 / FRAMES_PER_BEAT as f64;
        let expected = if beat >= 32.0 {
            release_samples += 1;
            1000.0
        } else {
            10.0_f64.powf(-lane.value_at(beat, AutomationScale::Linear) / 20.0)
        };
        let actual = f64::from(flat) / f64::from(faded);
        assert!(
            (actual - expected).abs() < 1e-4,
            "beat {beat}: {actual} != {expected}"
        );
    }
    assert!(release_samples > 0);

    let range = read(Render::range(
        doc.project(),
        "16".parse().unwrap(),
        Some("20".parse().unwrap()),
        Some(0.0),
        SAMPLE_RATE,
    ));
    assert_samples(
        &faded[16 * FRAMES_PER_BEAT * 2..20 * FRAMES_PER_BEAT * 2],
        &range,
        1e-6,
    );
}

#[test]
fn post_fader_sends_follow_the_lane_and_track_scope_bypasses_mute() {
    let mut doc = song();
    fade(&mut doc);
    edit(&mut doc, "track pan", &["t1", "-1"]);
    edit(&mut doc, "return add", &["drive", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "0"]);
    edit(&mut doc, "send set", &["t1", "r1", "0"]);
    let returned = |project| {
        read(
            Render::return_range(project, "r1", Ticks::ZERO, None, Some(0.0), SAMPLE_RATE)
                .expect("fixture has a return"),
        )
    };
    let track = |project: &Project| {
        read(
            Render::track_range(project, "t1", Ticks::ZERO, None, Some(0.0), SAMPLE_RATE)
                .expect("fixture has a track"),
        )
    };
    let dry = track(doc.project());
    assert_samples(&dry, &returned(doc.project()), 1e-6);
    let peak = |bar| {
        let samples_per_bar = 4 * FRAMES_PER_BEAT * 2;
        dry.chunks_exact(samples_per_bar)
            .nth(bar)
            .expect("fixture has eight bars")
            .iter()
            .map(|x| x.abs())
            .fold(0.0, f32::max)
    };
    assert!(peak(7) < peak(0) * 0.01);
    assert!(
        dry.as_chunks::<2>()
            .0
            .iter()
            .all(|frame| frame[1].abs().to_bits() == 0)
    );
    edit(&mut doc, "track mute", &["t1", "on"]);
    assert!(
        render(doc.project(), Some(0.0))
            .iter()
            .all(|x| x.abs().to_bits() == 0)
    );
    assert_samples(&dry, &track(doc.project()), 0.0);
}

#[test]
fn an_automated_strip_keeps_a_delayed_tail_even_with_a_quiet_base() {
    let mut doc = song();
    edit(&mut doc, "patch new", &["echo"]);
    edit(&mut doc, "block add", &["echo", "osc"]);
    edit(&mut doc, "block add", &["echo", "delay"]);
    edit(&mut doc, "block set", &["echo", "delay1.time", "0.5"]);
    edit(&mut doc, "block set", &["echo", "delay1.feedback", "0"]);
    edit(&mut doc, "block set", &["echo", "delay1.mix", "1"]);
    edit(&mut doc, "cable add", &["echo", "osc1.out", "delay1.in"]);
    edit(&mut doc, "cable add", &["echo", "delay1.out", "out.in"]);
    edit(&mut doc, "track patch", &["t1", "echo"]);
    // Cut into the note's first bar, before the wet-only echo begins.
    let render_tail = |project: &Project| {
        read(Render::range(
            project,
            Ticks::ZERO,
            Some(Ticks::ONE),
            None,
            SAMPLE_RATE,
        ))
    };
    let expected = render_tail(doc.project());
    assert!(
        expected[2 * FRAMES_PER_BEAT..]
            .iter()
            .any(|x| x.abs() > 0.01)
    );
    edit(&mut doc, "track volume", &["t1", "-60"]);
    edit(&mut doc, "automation set", &["t1", "volume", "0", "0"]);
    assert_samples(&expected, &render_tail(doc.project()), 1e-6);
}
