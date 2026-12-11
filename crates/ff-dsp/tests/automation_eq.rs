//! A track insert applies EQ automation to the audio it renders.
#![forbid(unsafe_code)]

use std::{f64::consts::TAU, sync::Arc};

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, Pcm, Render, SAMPLE_RATE, measure};

const BEAT: usize = SAMPLE_RATE as usize / 2;
const FREQUENCY: &str = "i1.band1.frequency";
const GAIN: &str = "i1.band1.gain";

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("apply test edit");
}

fn song(signal: impl FnMut(usize) -> f32) -> (Document, AudioPool) {
    let mut doc = Document::new(Project::new("automated EQ"));
    edit(&mut doc, "track add", &["mix", "--audio"]);
    doc.execute(Command::AudioImport {
        track: Some("t1".into()),
        file: "mix.wav".into(),
        source_stem: Some("mix".into()),
        seconds: Some(8.5),
        start: None,
        length: Some("17".parse().expect("clip length in beats")),
    })
    .expect("attach PCM clip");
    let mut pool = AudioPool::default();
    pool.insert(
        "mix.wav".into(),
        Arc::new(Pcm {
            rate: SAMPLE_RATE,
            frames: (0..17 * BEAT)
                .map(signal)
                .map(|sample| [sample; 2])
                .collect(),
        }),
    );
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    (doc, pool)
}

fn track(doc: &Document, pool: &AudioPool) -> Vec<[f32; 2]> {
    let mut render = Render::with_audio(
        doc.project(),
        pool,
        Some("t1"),
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("track render");
    let mut audio = vec![[0.0; 2]; 17 * BEAT];
    assert_eq!(render.read(audio.as_flattened_mut()), audio.len());
    audio
}

fn high_pass(doc: &mut Document) {
    edit(
        doc,
        "track insert eq",
        &[
            "t1",
            "i1",
            "1",
            "--shape",
            "high_pass",
            "--slope",
            "24",
            "--frequency-hz",
            "40",
        ],
    );
    edit(doc, "automation set", &["t1", FREQUENCY, "0", "40"]);
    edit(doc, "automation set", &["t1", FREQUENCY, "16", "4000"]);
}

#[expect(clippy::cast_possible_truncation, reason = "PCM samples are f32")]
fn sine(frame: usize) -> f32 {
    (0.25 * (TAU * 1_000.0 * frame as f64 / f64::from(SAMPLE_RATE)).sin()) as f32
}

fn last_beat_gain(swept: &[[f32; 2]], dry: &[[f32; 2]]) -> f64 {
    let power = |audio: &[[f32; 2]]| {
        audio[16 * BEAT..]
            .iter()
            .map(|frame| f64::from(frame[0]).powi(2))
            .sum::<f64>()
    };
    10.0 * (power(swept) / power(dry)).log10()
}

#[test]
fn high_pass_sweep_brightens_noise_without_clicks_and_cuts_one_khz() {
    let mut seed = 1_u32;
    let (mut doc, pool) = song(|_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // Leave headroom for the static filter's phase response as well as the sweep.
        ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 0.25
    });
    let dry = track(&doc, &pool);
    high_pass(&mut doc);
    let swept = track(&doc, &pool);
    let centroid = |frames: &[[f32; 2]]| {
        measure(frames.as_flattened(), SAMPLE_RATE)
            .centroid_hz
            .expect("audible noise")
    };
    let start = centroid(&swept[..BEAT]);
    let end = centroid(&swept[15 * BEAT..16 * BEAT]);
    assert!(end > start, "centroid: {start} -> {end} Hz");
    let max_step = |audio: &[[f32; 2]]| {
        audio
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).abs())
            .fold(0.0, f32::max)
    };
    let (dry_step, swept_step) = (max_step(&dry), max_step(&swept));
    assert!(
        swept_step <= dry_step + 0.05,
        "dry: {dry_step}, sweep: {swept_step}"
    );

    let (mut doc, pool) = song(sine);
    let dry = track(&doc, &pool);
    high_pass(&mut doc);
    let cut = last_beat_gain(&track(&doc, &pool), &dry);
    assert!(cut <= -20.0, "1 kHz at the 4 kHz endpoint: {cut} dB");
}

#[test]
fn peak_gain_sweep_cuts_twelve_db_and_disabling_restores_the_static_eq() {
    let (mut doc, pool) = song(sine);
    edit(
        &mut doc,
        "track insert eq",
        &[
            "t1",
            "i1",
            "1",
            "--shape",
            "peak",
            "--frequency-hz",
            "1000",
            "--gain-db",
            "3",
        ],
    );
    let static_eq = track(&doc, &pool);
    edit(
        &mut doc,
        "track insert eq",
        &["t1", "i1", "1", "--gain-db", "0"],
    );
    let dry = track(&doc, &pool);
    edit(
        &mut doc,
        "track insert eq",
        &["t1", "i1", "1", "--gain-db", "3"],
    );
    edit(&mut doc, "automation set", &["t1", GAIN, "0", "0"]);
    edit(&mut doc, "automation set", &["t1", GAIN, "16", "-12"]);
    let cut = last_beat_gain(&track(&doc, &pool), &dry);
    assert!((cut + 12.0).abs() < 1.0, "1 kHz gain: {cut} dB");
    edit(&mut doc, "automation enable", &["t1", GAIN, "off"]);
    let disabled = track(&doc, &pool);
    assert_eq!(disabled, static_eq);
}
