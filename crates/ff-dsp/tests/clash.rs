//! Compare the timing and levels of known signals in the rendered clash report.

use std::{f64::consts::TAU, sync::Arc};

use ff_core::{Project, Ticks};
use ff_dsp::{AudioPool, ClashReading, Pcm, Render, SAMPLE_RATE};
use serde_json::json;

const BEAT: u32 = SAMPLE_RATE * 6 / 5; // 50 BPM

fn reading(a: impl Fn(u32) -> f32, b: impl Fn(u32) -> f32) -> ClashReading {
    let count = BEAT * 8;
    let track = |id: &str, clip: &str, file: &str| {
        json!({"id":id,"name":id,"kind":"audio","volume_db":0,"muted":false,
            "pan":0,"soloed":false,"sends":[],"automation":[],"patch":"init",
            "clips":[{"id":clip,"start":0,"length":8,"loops":1,"notes":[],
                "audio":{"file":file,"seconds":9.6,"offset":0,"gain_db":0}}]})
    };
    let project: Project = serde_json::from_value(json!({
        "format":"fast-forward","format_version":2,"name":"song","tempo":50,
        "loop":{"on":false,"start":0,"end":16},"master":{"volume_db":0,"limiter":false},
        "tracks":[track("t1", "c1", "a.wav"), track("t2", "c2", "b.wav")],
        "returns":[],"next_id":{"track":3,"note":1,"clip":3,"return":1}
    }))
    .expect("valid two-track audio project");
    let mut pool = AudioPool::default();
    let a: &dyn Fn(u32) -> f32 = &a;
    for (file, signal) in [("a.wav", a), ("b.wav", &b)] {
        pool.insert(
            file.into(),
            Arc::new(Pcm {
                rate: SAMPLE_RATE,
                frames: (0..count).map(|i| [signal(i); 2]).collect(),
            }),
        );
    }
    let render = |track| {
        Render::with_audio(
            &project,
            &pool,
            Some(track),
            Ticks::ZERO,
            None,
            Some(0.0),
            SAMPLE_RATE,
        )
        .expect("render for an existing track")
    };
    render("t1")
        .try_clash(render("t2"))
        .expect("native renders at the same rate")
}

#[expect(clippy::cast_possible_truncation, reason = "rendered samples are f32")]
fn tone(hz: f64, dbfs: f64, i: u32) -> f32 {
    let phase = TAU * f64::from(i) * hz / f64::from(SAMPLE_RATE);
    (10.0_f64.powf(dbfs / 20.0) * phase.sin()) as f32
}

#[test]
fn simultaneous_tones_find_one_range_and_the_louder_source() {
    let report = reading(|i| tone(60.0, -38.0, i), |i| tone(60.0, -44.0, i));
    assert_eq!(report.bands.len(), 31);
    assert_eq!(report.ranges.len(), 1, "{:?}", report.ranges);
    let range = &report.ranges[0];
    assert!(range.low_hz < 63.0 && range.high_hz > 63.0);
    assert!(range.overlap > 0.95, "{range:?}");
    assert!((range.a_db - range.b_db - 6.0).abs() < 0.1);
    assert_eq!(serde_json::to_value(range).unwrap()["louder"], "a");
}

#[test]
fn alternating_tones_do_not_clash() {
    let report = reading(
        |i| {
            if (i / BEAT).is_multiple_of(2) {
                tone(60.0, -38.0, i)
            } else {
                0.0
            }
        },
        |i| {
            if (i / BEAT).is_multiple_of(2) {
                0.0
            } else {
                tone(60.0, -38.0, i)
            }
        },
    );
    assert!(report.ranges.is_empty(), "{:?}", report.ranges);
    assert!(report.bands.iter().all(|band| band.overlap < 0.25));
}

#[test]
fn high_narrowband_noise_and_silence_do_not_clash_with_bass() {
    // Hold seeded noise for 256 samples to keep its sidebands around the 2 kHz carrier.
    let report = reading(
        |i| tone(60.0, -38.0, i),
        |i| {
            let seed = (i / 256)
                .wrapping_mul(747_796_405)
                .wrapping_add(2_891_336_453);
            let noise = (seed ^ (seed >> 16)) as f32 / 2.0_f32.powi(31) - 1.0;
            noise * tone(2_000.0, -30.0, i)
        },
    );
    assert!(report.ranges.is_empty(), "{:?}", report.ranges);

    let report = reading(|i| tone(60.0, -38.0, i), |_| 0.0);
    assert!(report.ranges.is_empty());
    assert!(
        report
            .bands
            .iter()
            .all(|band| band.overlap == 0.0 && band.a_db.is_none() && band.b_db.is_none())
    );
}
