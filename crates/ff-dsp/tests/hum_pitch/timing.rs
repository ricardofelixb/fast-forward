//! Manual release-mode measurement, separate from accuracy assertions.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

use ff_dsp::PitchDetector;

use super::{RATES, hz, mcleod::McLeod, noise_only, tone};

fn measure<'a>(
    windows: impl Iterator<Item = &'a [f32]> + Clone,
    mut estimate: impl FnMut(&[f32]),
) -> (u32, f64, f64) {
    for pcm in windows.clone().take(4) {
        estimate(pcm);
    }
    let (mut count, mut total, mut max) = (0, Duration::ZERO, Duration::ZERO);
    for pcm in windows {
        let start = Instant::now();
        estimate(pcm);
        let elapsed = start.elapsed();
        count += 1;
        total += elapsed;
        max = max.max(elapsed);
    }
    (
        count,
        total.as_secs_f64() * 1000.0 / f64::from(count),
        max.as_secs_f64() * 1000.0,
    )
}

#[test]
#[ignore = "manual release timing, not a wall-clock CI assertion"]
fn hum_pitch_timing() {
    let path = env::var_os("FF_PITCH_TIMING_REPORT").expect("set the timing report path");
    let mut report = String::from(
        "| Detector | Hz | Fixture | Windows | Mean ms | Max ms | 10 ms minus max |\n\
         | --- | ---: | --- | ---: | ---: | ---: | ---: |\n",
    );
    for rate in RATES {
        let yin = PitchDetector::new(rate).unwrap();
        let mut mcleod = McLeod::new(rate);
        let frames = rate as usize * 2;
        for (name, pcm) in [
            (
                "MIDI 36 stack + noise",
                tone(rate, frames, hz(36.0), "stack + noise"),
            ),
            ("noise only", noise_only(frames)),
        ] {
            let windows = pcm.windows(yin.window_frames()).step_by(yin.hop_frames());
            let y = measure(windows.clone(), |pcm| {
                black_box(yin.estimate(black_box(pcm)));
            });
            let m = measure(windows, |pcm| {
                black_box(mcleod.estimate(black_box(pcm)));
            });
            for (detector, (count, mean, max)) in [("YIN", y), ("McLeod", m)] {
                writeln!(
                    report,
                    "| {detector} | {rate} | {name} | {count} | {mean:.3} | {max:.3} | {:.3} |",
                    10.0 - max,
                )
                .unwrap();
            }
        }
    }
    fs::write(path, report).unwrap();
}
