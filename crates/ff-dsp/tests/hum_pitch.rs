//! Device-free pitch comparison on generated mono PCM.
#![forbid(unsafe_code)]

#[path = "hum_pitch/mcleod.rs"]
mod mcleod;

use std::env;
use std::f64::consts::TAU;
use std::fmt::Write as _;
use std::fs;

use ff_dsp::PitchDetector;

const RATES: [u32; 4] = [32_000, 44_100, 48_000, 96_000];
const TIMBRES: [&str; 3] = ["sine", "stack", "stack + noise"];
const MIN_RMS: f64 = -48.0;
const MIN_CLARITY: f64 = 0.75;
const SEED: u32 = 41;

fn hz(midi: f64) -> f64 {
    440.0 * 2.0_f64.powf((midi - 69.0) / 12.0)
}

// A fixed generator and seed keep the PCM independent of device and block size.
fn white_noise(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    f64::from(*seed) / 2.0_f64.powi(31) - 1.0
}

#[expect(clippy::cast_possible_truncation, reason = "the capture format is f32")]
fn noise_only(frames: usize) -> Vec<f32> {
    let mut seed = SEED;
    (0..frames).map(|_| white_noise(&mut seed) as f32).collect()
}

fn power(pcm: &[f64]) -> f64 {
    pcm.iter().map(|s| s * s).sum::<f64>()
}

#[expect(clippy::cast_possible_truncation, reason = "the capture format is f32")]
fn tone(rate: u32, frames: usize, hz: f64, timbre: &str) -> Vec<f32> {
    let mut pcm: Vec<_> = (0..frames)
        .map(|frame| {
            let phase = TAU * hz * frame as f64 / f64::from(rate) + 0.37;
            if timbre == "sine" {
                0.5 * phase.sin()
            } else {
                0.5 * (0.3 * phase.sin() + 0.6 * (2.0 * phase).sin() + 0.1 * (3.0 * phase).sin())
            }
        })
        .collect();
    if timbre == "stack + noise" {
        let mut seed = SEED;
        let noise: Vec<_> = (0..frames).map(|_| white_noise(&mut seed)).collect();
        let scale = (power(&pcm) / power(&noise)).sqrt() / 10.0;
        for (sample, noise) in pcm.iter_mut().zip(noise) {
            *sample += noise * scale;
        }
    }
    pcm.into_iter().map(|s| s as f32).collect()
}

#[derive(Default)]
struct Score {
    decisions: u32,
    hits: u32,
    octaves: u32,
    rejected: u32,
    max_cents: f64,
}

impl Score {
    fn add(&mut self, guess: Option<f64>, expected: f64) {
        self.decisions += 1;
        if let Some(guess) = guess {
            assert!(guess.is_finite() && guess > 0.0);
            let cents = (1200.0 * (guess / expected).log2()).abs();
            self.hits += u32::from(cents <= 35.0);
            let octaves = (cents / 1200.0).round();
            self.octaves += u32::from(octaves >= 1.0 && (cents - 1200.0 * octaves).abs() <= 35.0);
            self.max_cents = self.max_cents.max(cents);
        } else {
            self.rejected += 1;
        }
    }

    fn qualifies(&self) -> bool {
        self.hits * 100 >= self.decisions * 98 && self.octaves == 0
    }

    fn report(&self, report: &mut String, detector: &str, rate: u32, timbre: &str) {
        writeln!(
            report,
            "| {detector} | {rate} | {timbre} | {} | {} | {} | {} | {:.2} |",
            self.decisions, self.hits, self.rejected, self.octaves, self.max_cents,
        )
        .expect("writing to a String cannot fail");
    }
}

#[test]
fn hum_pitch_matrix() {
    let mut report = String::from(
        "| Detector | Hz | Timbre | Decision frames | Within 35 cents | Rejected | Octave errors | Max accepted cents |\n\
         | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |\n",
    );
    let mut unvoiced = String::from(
        "\n| Hz | Frames per fixture | YIN silence | YIN noise | McLeod silence | McLeod noise |\n\
         | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    );
    let mut yin_passes = true;
    for rate in RATES {
        let yin = PitchDetector::new(rate).expect("matrix rate is supported");
        let window = yin.window_frames();
        let hop = yin.hop_frames();
        let mut mcleod = mcleod::McLeod::new(rate);
        let mut guess = |pcm: &[f32]| {
            let yin = yin.estimate(pcm).map(|pitch| {
                assert!(pitch.rms_dbfs.is_finite() && pitch.rms_dbfs >= MIN_RMS);
                assert!((MIN_CLARITY..=1.0).contains(&pitch.clarity));
                pitch.hz
            });
            [yin, mcleod.estimate(pcm)]
        };
        for timbre in TIMBRES {
            let [mut yin_score, mut mcleod_score] = [Score::default(), Score::default()];
            // Fifths of a semitone: omit only the two detunings outside MIDI 36..=84.
            let tones = (36..=84).flat_map(|midi| {
                let center = midi * 5;
                (center - 1..=center + 1).filter(|steps| (180..=420).contains(steps))
            });
            for steps in tones {
                let expected = hz(f64::from(steps) / 5.0);
                let pcm = tone(rate, window + 5 * hop, expected, timbre);
                for pcm in pcm.windows(window).step_by(hop) {
                    let [yin, mcleod] = guess(pcm);
                    yin_score.add(yin, expected);
                    mcleod_score.add(mcleod, expected);
                }
            }
            assert_eq!(yin_score.decisions, 145 * 6);
            yin_passes &= yin_score.qualifies();
            yin_score.report(&mut report, "YIN", rate, timbre);
            mcleod_score.report(&mut report, "McLeod", rate, timbre);
        }
        let frames = rate as usize * 2;
        let mut accepted = [[0_u32; 2]; 2];
        for (i, pcm) in [vec![0.0; frames], noise_only(frames)].iter().enumerate() {
            for pcm in pcm.windows(window).step_by(hop) {
                let [yin, mcleod] = guess(pcm);
                accepted[0][i] += u32::from(yin.is_some());
                accepted[1][i] += u32::from(mcleod.is_some());
            }
        }
        yin_passes &= accepted[0] == [0; 2];
        let [[ys, yn], [ms, mn]] = accepted;
        let decisions = (frames - window) / hop + 1;
        writeln!(
            unvoiced,
            "| {rate} | {decisions} | {ys} | {yn} | {ms} | {mn} |"
        )
        .expect("writing to a String cannot fail");
    }
    report.push_str(&unvoiced);
    if let Some(path) = env::var_os("FF_PITCH_MATRIX_REPORT") {
        fs::write(path, &report).expect("write the requested matrix report");
    }
    assert!(yin_passes, "YIN must pass every cell:\n{report}");
}
