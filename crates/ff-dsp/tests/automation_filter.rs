//! Offline cutoff automation affects the track's own filter, not the shared patch.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE, measure};

const BAR: usize = SAMPLE_RATE as usize * 2 * 2; // 120 BPM, four beats, stereo
const TARGET: &str = "filter1.cutoff";

fn edit(doc: &mut Document, commands: &[&str]) {
    for command in commands {
        let mut words = command.split_whitespace();
        let name = format!(
            "{} {}",
            words.next().expect("group"),
            words.next().expect("verb")
        );
        doc.execute(Command::parse_text(&name, &words.collect::<Vec<_>>()).expect("valid command"))
            .expect("valid edit");
    }
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("filter sweep"));
    edit(
        &mut doc,
        &[
            "tempo set 120",
            "patch new shared --from init",
            "track add lead --patch shared",
            "track add bass --patch shared",
            "clip add t1 0 4",
            "clip loop c1 8",
            "note add t1 C3 0 4",
            "clip add t2 0 4",
            "clip loop c2 8",
            "note add t2 G3 0 4",
        ],
    );
    doc
}

fn read(mut render: Render) -> Vec<f32> {
    let mut audio = vec![0.0; render.max_frames() * 2];
    let frames = render.read(&mut audio);
    audio.truncate(frames * 2);
    audio
}

fn track(doc: &Document, id: &str) -> Vec<f32> {
    read(
        Render::track_range(doc.project(), id, Ticks::ZERO, None, None, SAMPLE_RATE)
            .expect("test track"),
    )
}

fn centroid(audio: &[f32]) -> f64 {
    measure(audio, SAMPLE_RATE)
        .centroid_hz
        .expect("audible test note")
}

fn assert_identical(a: &[f32], b: &[f32]) {
    assert!(
        a.iter()
            .map(|v| v.to_bits())
            .eq(b.iter().map(|v| v.to_bits()))
    );
}

fn sweep(doc: &mut Document) {
    edit(
        doc,
        &[
            "automation set t1 filter1.cutoff 0 200",
            "automation set t1 filter1.cutoff 32 8000",
        ],
    );
}

#[test]
fn an_automated_envelope_release_extends_the_render_without_editing_the_shared_patch() {
    let mut doc = song();
    let dry = track(&doc, "t1");
    let other = track(&doc, "t2");
    edit(&mut doc, &["automation set t1 env1.release 0 1"]);
    let released = track(&doc, "t1");
    assert!(released.len() > dry.len());
    assert!(
        released[dry.len()..]
            .iter()
            .any(|sample| sample.abs() > 1e-3)
    );
    assert_identical(&track(&doc, "t2"), &other);
    edit(&mut doc, &["automation enable t1 env1.release off"]);
    assert_identical(&track(&doc, "t1"), &dry);
}

#[test]
fn each_repeat_of_the_sweep_is_brighter_on_the_automated_track_only() {
    let mut doc = song();
    let dry = track(&doc, "t1");
    let other = track(&doc, "t2");
    let patches = doc.project().patches().to_vec();
    sweep(&mut doc);
    let swept = track(&doc, "t1");
    assert_eq!(doc.project().patches(), patches);
    assert_identical(&track(&doc, "t2"), &other);
    assert_eq!(swept.len(), dry.len());
    assert!(swept.len() > 8 * BAR);
    for audio in [&dry, &swept] {
        assert!(audio[8 * BAR..].iter().any(|sample| sample.abs() > 1e-3));
    }
    let bars: Vec<_> = swept
        .as_chunks::<BAR>()
        .0
        .iter()
        .map(|bar| centroid(bar))
        .collect();
    assert_eq!(bars.len(), 8);
    assert!(
        bars.windows(2).all(|pair| pair[0] < pair[1]),
        "bar centroids: {bars:?}"
    );
    assert!(bars[7] >= 2.0 * bars[0], "bar centroids: {bars:?}");

    // A plain track sent at unity through a transparent return uses the same sweep.
    edit(
        &mut doc,
        &["return add wet --effect drive", "send set t1 r1 0"],
    );
    doc.execute(Command::parse_text("return effect set", &["r1", "drive1.amount", "0"]).unwrap())
        .unwrap();
    let wet = read(
        Render::return_range(doc.project(), "r1", Ticks::ZERO, None, None, SAMPLE_RATE).unwrap(),
    );
    assert_eq!(wet, swept);
}

#[test]
fn a_constant_lane_matches_the_base_cutoff_and_leaves_modulation_and_keytrack_intact() {
    let mut doc = song();
    edit(&mut doc, &["block set shared filter1.cutoff 500"]);
    let expected = track(&doc, "t1");
    edit(
        &mut doc,
        &[
            "block set shared filter1.cutoff 8000",
            "automation set t1 filter1.cutoff 16 500",
        ],
    );
    let overridden = track(&doc, "t1");
    assert_eq!(expected.len(), overridden.len());
    assert!(
        expected
            .iter()
            .zip(&overridden)
            .all(|(a, b)| (a - b).abs() <= 1e-6)
    );

    edit(
        &mut doc,
        &["cable add shared env1.out filter1.cutoff --amount 48"],
    );
    let modulated = track(&doc, "t1");
    assert!(centroid(&modulated[..BAR]) > centroid(&overridden[..BAR]));

    edit(
        &mut doc,
        &[
            "cable remove shared env1.out filter1.cutoff",
            "note set n1 --pitch C5",
        ],
    );
    let untracked = track(&doc, "t1");
    edit(&mut doc, &["block set shared filter1.keytrack 1"]);
    assert!(centroid(&track(&doc, "t1")[..BAR]) > centroid(&untracked[..BAR]));
}

#[test]
fn disabled_and_unresolved_lanes_match_no_lane() {
    let mut doc = song();
    let dry = track(&doc, "t1");
    sweep(&mut doc);
    edit(&mut doc, &["automation enable t1 filter1.cutoff off"]);
    assert_identical(&track(&doc, "t1"), &dry);
    edit(
        &mut doc,
        &[
            "automation enable t1 filter1.cutoff on",
            "track patch t1 factory:sub-bass",
        ],
    );
    let unresolved = track(&doc, "t1");
    assert!(
        doc.project()
            .resolve_automation_target(doc.project().track("t1").unwrap(), TARGET)
            .is_none()
    );
    edit(&mut doc, &["automation clear t1 filter1.cutoff"]);
    assert_identical(&track(&doc, "t1"), &unresolved);
}
