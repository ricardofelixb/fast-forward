//! Ordered inserts on note and audio tracks, through live and scoped offline mixing.
#![forbid(unsafe_code)]

use std::{f64::consts::TAU, path::Path, sync::Arc};

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{
    AudioPool, Compressor, CompressorSettings, Master, Mixer, Pcm, Render, SAMPLE_RATE,
    eq::{EqBand, EqBandKind, EqSettings, Equalizer, FLAT_BANDS},
    live_changes,
};

const BEAT: usize = SAMPLE_RATE as usize / 2;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("apply test edit");
}

fn constant_patch(doc: &mut Document) {
    edit(doc, "patch new", &["constant"]);
    edit(doc, "cable add", &["constant", "note.vel", "out.in"]);
}

fn song(audio_bass: bool, kick_first: bool) -> (Document, AudioPool, &'static str, &'static str) {
    let mut doc = Document::new(Project::new("ducking"));
    edit(&mut doc, "master limiter", &["off"]);
    constant_patch(&mut doc);
    let (bass, kick) = if kick_first {
        ("t3", "t1")
    } else {
        ("t1", "t3")
    };
    let mut pool = AudioPool::default();
    let mut tracks = [(bass, "bass", "0", "3"), (kick, "kick", "1", "4")];
    if kick_first {
        tracks.reverse();
    }
    for (id, name, start, length) in tracks {
        if id == "t3" {
            // Leave a hole in the scope between the bass and its detector source.
            edit(&mut doc, "track add", &["unrelated"]);
        }
        if (id == bass) == audio_bass {
            edit(&mut doc, "track add", &[name, "--audio"]);
            doc.execute(Command::AudioImport {
                track: Some(id.into()),
                file: "tone.wav".into(),
                source_stem: Some(name.into()),
                seconds: Some(2.0),
                start: Some(start.parse().expect("start beat")),
                length: Some(length.parse().expect("length in beats")),
            })
            .expect("attach PCM clip");
            pool.insert(
                "tone.wav".into(),
                Arc::new(Pcm {
                    rate: SAMPLE_RATE,
                    frames: vec![[0.5; 2]; BEAT * 4].into(),
                }),
            );
        } else {
            edit(&mut doc, "track add", &[name]);
            edit(&mut doc, "track patch", &[id, "constant"]);
            edit(
                &mut doc,
                "note add",
                &[id, "C4", start, length, "--vel", "127"],
            );
        }
    }
    edit(&mut doc, "track insert add", &[bass, "compressor"]);
    edit(
        &mut doc,
        "track insert compressor",
        &[
            bass,
            "i1",
            "--detector",
            kick,
            "--threshold-db",
            "-36",
            "--attack-ms",
            "0.1",
        ],
    );
    (doc, pool, bass, kick)
}

fn track(doc: &Document, pool: &AudioPool, id: &str) -> Render {
    Render::with_audio(
        doc.project(),
        pool,
        Some(id),
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .expect("track render")
}

fn samples(mut render: Render) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; render.max_frames()];
    let written = render.read(out.as_flattened_mut());
    out.truncate(written);
    out
}

#[test]
fn kick_ducks_a_bass_stem_without_entering_it_or_its_return() {
    for audio_bass in [false, true] {
        for kick_first in [false, true] {
            let (mut doc, pool, bass, kick) = song(audio_bass, kick_first);
            // A muted, panned, quiet key must still drive the detector before the strip.
            edit(&mut doc, "track mute", &[kick, "on"]);
            edit(&mut doc, "track volume", &[kick, "-60"]);
            edit(&mut doc, "track pan", &[kick, "1"]);
            let wet = samples(track(&doc, &pool, bass));
            let wet_rms = track(&doc, &pool, bass).measure().rms_dbfs.unwrap();
            edit(&mut doc, "track insert bypass", &[bass, "i1", "on"]);
            let dry = samples(track(&doc, &pool, bass));
            let dry_rms = track(&doc, &pool, bass).measure().rms_dbfs.unwrap();
            assert!(wet_rms < dry_rms - 3.0);
            assert_eq!(wet.len(), BEAT * 3, "detector cannot extend the stem");
            assert_eq!(wet[..BEAT], dry[..BEAT]);
            for (wet, dry) in wet[BEAT * 2..].iter().zip(&dry[BEAT * 2..]) {
                for channel in 0..2 {
                    assert!(wet[channel].abs() <= dry[channel].abs() * 0.15);
                }
            }

            edit(&mut doc, "track insert bypass", &[bass, "i1", "off"]);
            edit(&mut doc, "return add", &["linear", "--effect", "drive"]);
            edit(&mut doc, "return effect set", &["r1", "drive1.amount", "0"]);
            edit(&mut doc, "send set", &[bass, "r1", "0"]);
            edit(&mut doc, "track mute", &[kick, "off"]);
            let return_only = |doc: &Document| {
                Render::return_with_audio(
                    doc.project(),
                    &pool,
                    "r1",
                    Ticks::ZERO,
                    None,
                    Some(0.0),
                    SAMPLE_RATE,
                )
                .expect("return render")
            };
            assert_eq!(
                samples(return_only(&doc)),
                wet,
                "the unsent key must not enter or extend the return"
            );
            assert_eq!(return_only(&doc).measure().rms_dbfs, Some(wet_rms));

            // A source EQ cuts the key's own output, but not what the compressor sees.
            let key_rms = track(&doc, &pool, kick).measure().rms_dbfs.unwrap();
            edit(&mut doc, "track insert add", &[kick, "eq"]);
            edit(
                &mut doc,
                "track insert eq",
                &[
                    kick,
                    "i2",
                    "1",
                    "--frequency-hz",
                    "1000",
                    "--gain-db",
                    "-24",
                ],
            );
            assert!(track(&doc, &pool, kick).measure().rms_dbfs.unwrap() < key_rms - 20.0);
            assert_eq!(samples(track(&doc, &pool, bass)), wet);
            assert_eq!(samples(return_only(&doc)), wet);

            // Solo honours the strip mask but cannot starve a detector. Track scope
            // still exports the selected track even if its strip is muted by solo.
            edit(&mut doc, "track solo", &[bass, "on"]);
            let offline = samples(
                Render::with_audio(
                    doc.project(),
                    &pool,
                    None,
                    Ticks::ZERO,
                    None,
                    Some(0.0),
                    SAMPLE_RATE,
                )
                .unwrap(),
            );
            assert_eq!(
                offline[..wet.len()],
                wet.iter()
                    .map(|[l, r]| [2.0 * l, 2.0 * r])
                    .collect::<Vec<_>>()
            );
            assert!(
                // The note patch has a short de-click release after its gate ends.
                offline[wet.len() + SAMPLE_RATE as usize / 100..]
                    .iter()
                    .flatten()
                    .all(|x| x.abs().to_bits() == 0)
            );
            let mut live = Mixer::live_with(doc.project(), SAMPLE_RATE, &pool);
            // Render compensates for the master delay, which live playback keeps even with limiting off.
            let latency = Master::new(doc.project().master(), SAMPLE_RATE).latency();
            for frame in 0..offline.len() + latency {
                live.schedule_live(|beat| beat * f64::from(SAMPLE_RATE) / 2.0);
                let actual = live.next_live_frame(frame, true);
                if frame >= latency {
                    assert_eq!(actual, offline[frame - latency], "frame {frame}");
                }
            }
            edit(&mut doc, "track solo", &[bass, "off"]);
            edit(&mut doc, "track solo", &[kick, "on"]);
            edit(&mut doc, "track mute", &[bass, "on"]);
            assert_eq!(samples(track(&doc, &pool, bass)), wet);
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "PCM fixtures use f32 samples"
)]
fn tones(audio: bool, rate: u32) -> (Document, AudioPool) {
    let mut doc = Document::new(Project::new("EQ tones"));
    edit(&mut doc, "master limiter", &["off"]);
    let mut pool = AudioPool::default();
    if audio {
        edit(&mut doc, "track add", &["tones", "--audio"]);
        doc.execute(Command::AudioImport {
            track: Some("t1".into()),
            file: "tones.wav".into(),
            source_stem: Some("tones".into()),
            seconds: Some(1.0),
            start: Some(Ticks::ZERO),
            length: Some("2".parse().expect("two beats")),
        })
        .expect("attach stereo test tones");
        pool.insert(
            "tones.wav".into(),
            Arc::new(Pcm {
                rate,
                frames: (0..rate)
                    .map(|i| {
                        let phase = TAU * f64::from(i) / f64::from(rate);
                        [440.0, 1760.0].map(|hz| (0.1 * (phase * hz).sin()) as f32)
                    })
                    .collect(),
            }),
        );
    } else {
        edit(&mut doc, "patch new", &["sine"]);
        edit(&mut doc, "block add", &["sine", "osc"]);
        edit(&mut doc, "block set", &["sine", "osc1.wave", "sine"]);
        edit(&mut doc, "cable add", &["sine", "osc1.out", "out.in"]);
        edit(&mut doc, "track add", &["tones"]);
        edit(&mut doc, "track patch", &["t1", "sine"]);
        for note in ["A4", "A6"] {
            edit(&mut doc, "note add", &["t1", note, "0", "2", "--vel", "20"]);
        }
    }
    (doc, pool)
}

fn amplitude(frames: &[[f32; 2]], rate: u32, hz: f64, channel: usize) -> f64 {
    let (sine, cosine) = frames
        .iter()
        .zip(0_u32..)
        .fold((0.0, 0.0), |(s, c), (frame, n)| {
            let phase = TAU * hz * f64::from(n) / f64::from(rate);
            let x = f64::from(frame[channel]);
            (s + x * phase.sin(), c + x * phase.cos())
        });
    sine.hypot(cosine)
}

#[test]
fn eq_shapes_a_note_or_audio_stem_at_the_render_rate() {
    for rate in [44_100, 96_000] {
        for audio in [false, true] {
            let (mut doc, pool) = tones(audio, rate);
            let render = |doc: &Document, target| {
                Render::with_audio(
                    doc.project(),
                    &pool,
                    target,
                    Ticks::ZERO,
                    None,
                    Some(0.0),
                    rate,
                )
                .expect("render test tones")
            };
            let dry = samples(render(&doc, Some("t1")));
            edit(&mut doc, "track insert add", &["t1", "eq"]);
            assert_eq!(
                samples(render(&doc, Some("t1"))),
                dry,
                "flat EQ is transparent"
            );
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
                    "440",
                    "--gain-db",
                    "-18",
                    "--q",
                    "4",
                ],
            );
            let wet = samples(render(&doc, Some("t1")));
            let window = rate as usize / 4..rate as usize / 2;
            for (hz, channel, expected_db) in [(440.0, 0, -18.0), (1760.0, usize::from(audio), 0.0)]
            {
                let dry = amplitude(&dry[window.clone()], rate, hz, channel);
                let wet = amplitude(&wet[window.clone()], rate, hz, channel);
                let delta = 20.0 * (wet / dry).log10();
                assert!(
                    (delta - expected_db).abs() < 0.2,
                    "audio={audio}, rate={rate}, hz={hz}: {delta} dB"
                );
            }
            let wet_rms = render(&doc, Some("t1")).measure().rms_dbfs.unwrap();
            let offline = samples(render(&doc, None));
            let mut live = Mixer::live_with(doc.project(), rate, &pool);
            let latency = Master::new(doc.project().master(), rate).latency();
            for frame in 0..offline.len() + latency {
                live.schedule_live(|beat| beat * f64::from(rate) / 2.0);
                let actual = live.next_live_frame(frame, true);
                if frame >= latency {
                    assert_eq!(actual, offline[frame - latency], "frame {frame}");
                }
            }
            edit(&mut doc, "track insert bypass", &["t1", "i1", "on"]);
            assert_eq!(samples(render(&doc, Some("t1"))), dry);
            assert!(wet_rms < render(&doc, Some("t1")).measure().rms_dbfs.unwrap() - 1.0);
        }
    }
}

#[test]
fn legacy_eq_renders_only_the_original_active_bands() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-core/tests/fixtures/four-band-eq.ffp");
    let mut doc = Document::new(Project::load(&path).unwrap());
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    let pool = AudioPool::default();
    let expanded = samples(track(&doc, &pool, "t1"));
    edit(&mut doc, "track insert bypass", &["t1", "i1", "on"]);
    let dry = samples(track(&doc, &pool, "t1"));

    let mut bands = FLAT_BANDS;
    bands[0] = EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 180.0,
        gain_db: -9.0,
    };
    bands[1] = EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 5000.0,
        gain_db: 2.0,
    };
    let mut reference = Equalizer::new(&EqSettings::new(SAMPLE_RATE, bands).unwrap());
    assert_ne!(dry, expanded);
    assert!(
        dry.into_iter()
            .map(|frame| reference.process(frame))
            .eq(expanded)
    );
}

#[test]
fn eighth_band_pass_shape_reaches_the_track_render() {
    let (mut doc, pool) = tones(true, SAMPLE_RATE);
    let dry = samples(track(&doc, &pool, "t1"));
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(
        &mut doc,
        "track insert eq",
        &[
            "t1",
            "i1",
            "8",
            "--shape",
            "low_pass",
            "--frequency-hz",
            "880",
            "--slope",
            "48",
        ],
    );
    let wet = samples(track(&doc, &pool, "t1"));
    let window = BEAT / 2..BEAT;
    let stopped = amplitude(&wet[window.clone()], SAMPLE_RATE, 1760.0, 1);
    let original = amplitude(&dry[window], SAMPLE_RATE, 1760.0, 1);
    assert!((20.0 * (stopped / original).log10() + 48.0).abs() < 3.0);
}

#[test]
fn live_eq_keeps_its_history_through_reorder_layout_and_bypass() {
    let (mut doc, pool) = tones(true, SAMPLE_RATE);
    let dry = samples(track(&doc, &pool, "t1"));
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    edit(
        &mut doc,
        "track insert compressor",
        &["t1", "i2", "--threshold-db", "-32"],
    );
    let mut live = Mixer::live_with(doc.project(), SAMPLE_RATE, &pool);
    let mut master = Master::new(doc.project().master(), SAMPLE_RATE);
    let mut eq = Equalizer::new(&EqSettings::flat(SAMPLE_RATE).unwrap());
    let mut compressor = Compressor::new(
        CompressorSettings {
            threshold_db: -32.0,
            ..CompressorSettings::default()
        },
        SAMPLE_RATE,
    );
    let mut bands = FLAT_BANDS;
    let apply = |live: &mut Mixer, doc: &mut Document, frame, command, args: &[&str]| {
        let before = doc.project().clone();
        edit(doc, command, args);
        for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
            live.change(change, frame, |beat| beat * f64::from(SAMPLE_RATE) / 2.0);
        }
    };
    let mut eq_first = true;
    let mut bypassed = false;
    for (frame, &source) in dry.iter().take(8_000).enumerate() {
        match frame {
            3_000 | 3_300 | 3_600 => {
                let (gain, text) = match frame {
                    3_000 => (-18.0, "-18"),
                    3_300 => (12.0, "12"),
                    _ => (-6.0, "-6"),
                };
                apply(
                    &mut live,
                    &mut doc,
                    frame,
                    "track insert eq",
                    &["t1", "i1", "2", "--gain-db", text],
                );
                bands[1].gain_db = gain;
                eq.set_settings(&EqSettings::new(SAMPLE_RATE, bands).unwrap());
            }
            3_100 => {
                apply(
                    &mut live,
                    &mut doc,
                    frame,
                    "track insert move",
                    &["t1", "i1", "2"],
                );
                eq_first = false;
            }
            3_200 => apply(&mut live, &mut doc, frame, "track add", &["silent"]),
            3_500 | 4_000 => {
                bypassed = frame == 3_500;
                apply(
                    &mut live,
                    &mut doc,
                    frame,
                    "track insert bypass",
                    &["t1", "i1", if bypassed { "on" } else { "off" }],
                );
            }
            _ => {}
        }
        let expected = if bypassed {
            compressor.process(source, None)
        } else if eq_first {
            compressor.process(eq.process(source), None)
        } else {
            eq.process(compressor.process(source, None))
        };
        assert_eq!(
            live.next_live_frame(frame, true),
            master.process(expected),
            "frame {frame}"
        );
    }
}

#[test]
fn model_and_dsp_compressors_start_with_the_same_defaults() {
    let model = ff_core::CompressorSettings::default();
    let dsp = CompressorSettings::default();
    assert_eq!(model.threshold_db.to_bits(), dsp.threshold_db.to_bits());
    assert_eq!(model.ratio.to_bits(), dsp.ratio.to_bits());
    assert_eq!(model.attack_ms.to_bits(), dsp.attack_ms.to_bits());
    assert_eq!(model.release_ms.to_bits(), dsp.release_ms.to_bits());
    assert_eq!(model.makeup_db.to_bits(), dsp.makeup_db.to_bits());
}

#[test]
fn live_reorder_and_bypass_keep_the_reduction_with_its_insert_id() {
    let mut doc = Document::new(Project::new("ordered"));
    edit(&mut doc, "master limiter", &["off"]);
    constant_patch(&mut doc);
    edit(&mut doc, "track add", &["bass"]);
    edit(&mut doc, "track patch", &["t1", "constant"]);
    let mut dry = Mixer::live(doc.project(), SAMPLE_RATE);
    dry.keyboard(doc.project().tracks()[0].key(), 60, 127);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    edit(
        &mut doc,
        "track insert compressor",
        &["t1", "i1", "--ratio", "1", "--makeup-db", "12"],
    );
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(&mut doc, "track insert move", &["t1", "i3", "2"]);
    let pool = AudioPool::default();
    let mut live = Mixer::live(doc.project(), SAMPLE_RATE);
    live.keyboard(doc.project().tracks()[0].key(), 60, 127);
    let mut makeup = Compressor::new(
        CompressorSettings {
            ratio: 1.0,
            makeup_db: 12.0,
            ..CompressorSettings::default()
        },
        SAMPLE_RATE,
    );
    let mut compressor = Compressor::new(CompressorSettings::default(), SAMPLE_RATE);
    let mut master = Master::new(doc.project().master(), SAMPLE_RATE);
    let latency = master.latency();
    for _ in 0..latency {
        dry.next_live_frame(0, false);
    }
    let source = dry.next_live_frame(0, false);
    for _ in 0..4_800 {
        let expected = master.process(compressor.process(makeup.process(source, None), None));
        assert_eq!(live.next_live_frame(0, false), expected);
    }
    let mut apply = |name: &str, args: &[&str], process: &mut dyn FnMut() -> [f32; 2]| {
        let before = doc.project().clone();
        edit(&mut doc, name, args);
        for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
            live.change(change, 0, |_| 0.0);
        }
        for _ in 0..=latency {
            assert_eq!(
                live.next_live_frame(0, false),
                master.process(process()),
                "{name}"
            );
        }
    };
    apply("track insert move", &["t1", "i2", "1"], &mut || {
        makeup.process(compressor.process(source, None), None)
    });
    apply("track insert bypass", &["t1", "i2", "on"], &mut || {
        makeup.process(source, None)
    });
    apply("track insert bypass", &["t1", "i2", "off"], &mut || {
        makeup.process(compressor.process(source, None), None)
    });
    compressor.set_settings(CompressorSettings {
        makeup_db: 6.0,
        ..CompressorSettings::default()
    });
    apply(
        "track insert compressor",
        &["t1", "i2", "--makeup-db", "6"],
        &mut || makeup.process(compressor.process(source, None), None),
    );
}
