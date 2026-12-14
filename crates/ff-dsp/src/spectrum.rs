use std::{f64::consts::TAU, sync::Arc};

use ff_core::CommandError;
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex64};
use serde::{Deserialize, Serialize};

use crate::Render;

pub(crate) const WINDOW: usize = 16_384;
pub(crate) const HOP: usize = 4_096;
const FLOOR_DBFS: f64 = -120.0;
pub(crate) const CENTRES: [f64; 31] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1_000.0, 1_250.0, 1_600.0, 2_000.0, 2_500.0, 3_150.0, 4_000.0, 5_000.0,
    6_300.0, 8_000.0, 10_000.0, 12_500.0, 16_000.0, 20_000.0,
];

/// Third-octave levels of the mono mean of a stereo render.
#[derive(Debug, Deserialize, Serialize)]
pub struct SpectrumReading {
    /// Duration in seconds, including any tail.
    pub duration_s: f64,
    /// Full-band RMS in dBFS, referenced to a full-scale sine.
    pub rms_dbfs: Option<f64>,
    /// Band levels in ascending frequency order.
    pub bands: Vec<BandLevel>,
    /// Whether the full-band RMS is below −120 dBFS.
    pub silent: bool,
}

/// A single third-octave band over the render's duration.
#[derive(Debug, Deserialize, Serialize)]
pub struct BandLevel {
    /// Nominal centre frequency in Hz.
    pub hz: f64,
    /// Exact lower band edge in Hz.
    pub low_hz: f64,
    /// Exact upper band edge in Hz.
    pub high_hz: f64,
    /// Mean power in dBFS, or none below −120 dBFS.
    pub level_db: Option<f64>,
    /// Power relative to the full-band power, or none below −120 dBFS.
    pub relative_db: Option<f64>,
}

pub(crate) struct Spectrum {
    fft: Arc<dyn RealToComplex<f64>>,
    hann: Vec<f64>,
    input: Vec<f64>,
    output: Vec<Complex64>,
    scratch: Vec<Complex64>,
    magnitudes: Vec<f64>,
    power_scale: f64,
}

impl Spectrum {
    pub(crate) fn new(window: usize) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(window);
        let hann: Vec<_> = (0..window).map(|i| hann(i, window)).collect();
        let power_scale = 1.0 / (window as f64 * hann.iter().map(|w| w * w).sum::<f64>());
        Self {
            hann,
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            magnitudes: vec![0.0; window / 2 + 1],
            power_scale,
            fft,
        }
    }

    fn transform(&mut self, len: usize, samples: impl Iterator<Item = f32>) {
        self.input[len..].fill(0.0);
        for (i, sample) in samples.enumerate() {
            let weight = if len == self.input.len() {
                self.hann[i]
            } else {
                hann(i, len)
            };
            self.input[i] = f64::from(sample) * weight;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("all buffers match the FFT plan");
    }

    pub(crate) fn centroid(&mut self, samples: &[f32]) -> Option<f64> {
        let frames = samples.as_chunks::<2>().0;
        let mut magnitude = 0.0;
        let mut weighted = 0.0;
        for channel in 0..2 {
            self.transform(frames.len(), frames.iter().map(|frame| frame[channel]));
            for (bin, sample) in self.output.iter().enumerate() {
                let weight = sample.norm();
                weighted += bin as f64 * weight;
                magnitude += weight;
            }
        }
        (magnitude > 0.0).then(|| weighted / magnitude)
    }

    pub(crate) fn magnitudes(&mut self, mono: &[f32]) -> &[f64] {
        self.transform(mono.len(), mono.iter().copied());
        for (magnitude, sample) in self.magnitudes.iter_mut().zip(&self.output) {
            *magnitude = sample.norm();
        }
        &self.magnitudes
    }

    // One-sided mean-square powers, compensating for the Hann window's energy.
    pub(crate) fn powers(&mut self, mono: &[f32]) -> &[f64] {
        assert_eq!(
            mono.len(),
            self.input.len(),
            "powers use a full Hann window"
        );
        self.powers_for(mono)
    }

    // One-sided mean-square powers for 1..=window samples, compensating for Hann energy.
    pub(crate) fn powers_for(&mut self, mono: &[f32]) -> &[f64] {
        assert!(
            !mono.is_empty() && mono.len() <= self.input.len(),
            "powers require 1..=window samples"
        );
        let scale = if mono.len() == self.input.len() {
            self.power_scale
        } else {
            let hann_energy: f64 = (0..mono.len()).map(|i| hann(i, mono.len()).powi(2)).sum();
            1.0 / (self.input.len() as f64 * hann_energy)
        };
        self.magnitudes(mono);
        let window = self.input.len();
        for (bin, magnitude) in self.magnitudes.iter_mut().enumerate() {
            let sided = if bin == 0 || bin * 2 == window {
                1.0
            } else {
                2.0
            };
            *magnitude = magnitude.powi(2) * sided * scale;
        }
        &self.magnitudes
    }
}

pub(crate) fn hann(index: usize, len: usize) -> f64 {
    0.5 - 0.5 * (TAU * (index as f64 + 0.5) / len as f64).cos()
}

#[derive(Debug)]
struct Band {
    low: f64,
    high: f64,
    bins: Vec<(usize, f64)>,
}

#[derive(Debug)]
pub(crate) struct ThirdOctaves([Band; CENTRES.len()]);

impl ThirdOctaves {
    pub(crate) fn new(window: usize, rate: u32) -> Self {
        let bin_hz = f64::from(rate) / window as f64;
        let nyquist = f64::from(rate) * 0.5;
        // Use the exact binary grid anchored at 1 kHz. Rounded labels would
        // leave gaps or double-count energy where adjacent bands meet.
        let edge = |index: usize| 1_000.0 * 2.0_f64.powf((index as f64 - 17.5) / 3.0);
        Self(std::array::from_fn(|i| {
            let (low, high) = (edge(i), edge(i + 1));
            let bins = (0..=window / 2)
                .filter_map(|bin| {
                    let start = ((bin as f64 - 0.5) * bin_hz).max(0.0);
                    let end = ((bin as f64 + 0.5) * bin_hz).min(nyquist);
                    let overlap = high.min(end) - low.max(start);
                    (overlap > 0.0).then(|| (bin, overlap / (end - start)))
                })
                .collect();
            Band { low, high, bins }
        }))
    }

    pub(crate) fn edges(&self, first: usize, last: usize) -> (f64, f64) {
        (self.0[first].low, self.0[last].high)
    }

    pub(crate) fn band_powers(&self, power: &[f64]) -> [f64; CENTRES.len()] {
        self.0.each_ref().map(|band| band.power(power))
    }

    pub(crate) fn low_power(&self, power: &[f64]) -> f64 {
        self.0
            .iter()
            .zip(CENTRES)
            .take_while(|&(_, hz)| hz < 100.0)
            .map(|(band, _)| band.power(power))
            .sum()
    }
}

impl Band {
    fn power(&self, bins: &[f64]) -> f64 {
        self.bins
            .iter()
            .map(|&(bin, weight)| bins[bin] * weight)
            .sum()
    }
}

/// Sliding mono Hann input, padded on both ends so no render samples are lost.
pub(crate) struct MonoFrames {
    stereo: Vec<f32>,
    mono: Vec<f32>,
    buffered: usize,
    eof: bool,
}

impl MonoFrames {
    pub(crate) fn new() -> Self {
        Self {
            stereo: vec![0.0; HOP * 2],
            mono: vec![0.0; WINDOW],
            buffered: 0,
            eof: false,
        }
    }

    pub(crate) fn restart(&mut self) {
        self.mono.fill(0.0);
        self.buffered = 0;
        self.eof = false;
    }

    /// Advance by one hop, returning the window and the newly read sample count.
    pub(crate) fn advance(
        &mut self,
        read: impl FnOnce(&mut [f32]) -> Result<usize, CommandError>,
    ) -> Result<Option<(&[f32], usize)>, CommandError> {
        if self.eof && self.buffered == 0 {
            return Ok(None);
        }
        self.mono.copy_within(HOP.., 0);
        let incoming = &mut self.mono[WINDOW - HOP..];
        incoming.fill(0.0);
        self.buffered = self.buffered.saturating_sub(HOP);
        let mut frames = 0;
        if !self.eof {
            frames = read(&mut self.stereo)?;
            self.eof = frames < HOP;
            if frames != 0 {
                self.buffered = WINDOW - HOP + frames;
            }
            for (out, &[left, right]) in incoming
                .iter_mut()
                .zip(self.stereo[..frames * 2].as_chunks::<2>().0)
            {
                *out = left.midpoint(right);
            }
        }
        Ok((self.buffered != 0).then_some((&self.mono, frames)))
    }
}

pub(super) fn render(render: &mut Render, rate: u32) -> Result<SpectrumReading, CommandError> {
    let mut spectrum = Spectrum::new(WINDOW);
    let bands = ThirdOctaves::new(WINDOW, rate);
    let mut frames = MonoFrames::new();
    let mut sums = [0.0; CENTRES.len()];
    let mut total = 0;
    let mut squares = 0.0;
    while let Some((mono, count)) = frames.advance(|out| render.try_read(out))? {
        total += count;
        for &sample in &mono[WINDOW - HOP..][..count] {
            squares += f64::from(sample).powi(2);
        }
        for (sum, power) in sums
            .iter_mut()
            .zip(bands.band_powers(spectrum.powers(mono)))
        {
            *sum += power;
        }
    }
    // Padding at both ends gives every sample the same sum of squared Hann
    // weights. Four quarter-window hops contribute one window's worth of weight.
    let full_power = squares / total.max(1) as f64;
    let rms_dbfs = level(full_power);
    let levels = bands
        .0
        .into_iter()
        .zip(CENTRES)
        .zip(sums)
        .map(|((band, hz), sum)| {
            let level_db = rms_dbfs.and_then(|_| level(sum * HOP as f64 / total as f64));
            BandLevel {
                hz,
                low_hz: band.low,
                high_hz: band.high,
                level_db,
                relative_db: level_db.zip(rms_dbfs).map(|(band, full)| band - full),
            }
        });
    Ok(SpectrumReading {
        duration_s: total as f64 / f64::from(rate),
        rms_dbfs,
        bands: levels.collect(),
        silent: rms_dbfs.is_none(),
    })
}

pub(crate) fn analyze_window(
    spectrum: &mut Spectrum,
    bands: &ThirdOctaves,
    mono: &[f32],
    rate: u32,
) -> SpectrumReading {
    let rate = rate.max(1);
    if mono.is_empty() {
        return SpectrumReading {
            duration_s: 0.0,
            rms_dbfs: None,
            bands: bands
                .0
                .iter()
                .zip(CENTRES)
                .map(|(band, hz)| BandLevel {
                    hz,
                    low_hz: band.low,
                    high_hz: band.high,
                    level_db: None,
                    relative_db: None,
                })
                .collect(),
            silent: true,
        };
    }
    let squares: f64 = mono.iter().map(|&sample| f64::from(sample).powi(2)).sum();
    let full_power = squares / mono.len() as f64;
    let rms_dbfs = level(full_power);
    let band_powers = if rms_dbfs.is_some() {
        bands.band_powers(spectrum.powers_for(mono))
    } else {
        [0.0; CENTRES.len()]
    };
    let levels = bands
        .0
        .iter()
        .zip(CENTRES)
        .zip(band_powers)
        .map(|((band, hz), power)| {
            let level_db = rms_dbfs.and_then(|_| level(power));
            BandLevel {
                hz,
                low_hz: band.low,
                high_hz: band.high,
                level_db,
                relative_db: level_db.zip(rms_dbfs).map(|(band, full)| band - full),
            }
        });
    SpectrumReading {
        duration_s: mono.len() as f64 / f64::from(rate),
        rms_dbfs,
        bands: levels.collect(),
        silent: rms_dbfs.is_none(),
    }
}

pub(crate) fn level(power: f64) -> Option<f64> {
    let db = power_dbfs(power);
    (db >= FLOOR_DBFS).then_some(db)
}

pub(crate) fn power_dbfs(power: f64) -> f64 {
    // A sine with peak amplitude 1 has mean-square power 0.5.
    10.0 * (2.0 * power).log10()
}
