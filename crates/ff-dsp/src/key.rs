use std::f64::consts::TAU;

use crate::spectrum::Spectrum;

/// Minimum confidence for reporting a detected key rather than an unknown one.
pub const MIN_KEY_CONFIDENCE: f64 = 0.2;
const RMS_GATE_POWER: f64 = 1e-5; // -50 dBFS squared amplitude
const PEAK_RATIO: f64 = 0.001; // -60 dB in magnitude
const PEAK_BAND: std::ops::RangeInclusive<f64> = 110.0..=3520.0;

// Krumhansl–Kessler profiles in semitone order, starting at the tonic.
const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Tuning-corrected distribution of spectral peaks over pitch classes.
#[derive(Debug)]
pub struct Chroma {
    /// Peak magnitudes folded into pitch classes from C, with a maximum of one.
    pub bins: [f64; 12],
    /// Estimated detuning from A4 = 440 Hz, rounded to cents in [-50, 50).
    pub tuning_cents: f64,
}

/// The best fit of a pitch-class histogram to a major or minor key.
#[derive(Debug)]
pub struct KeyEstimate {
    /// Winning tonic as a pitch class, with C as zero.
    pub root: u8,
    /// True for natural minor, false for major.
    pub minor: bool,
    /// Correlation weighted by the lead over the best key with different notes.
    pub confidence: f64,
    /// The next three keys by correlation, as (root, minor, correlation).
    pub alternatives: Vec<(u8, bool, f64)>,
}

/// Folds spectral peaks from full, half-overlapping Hann windows into chroma.
/// Returns `None` if no window contains peaks in the analysis band.
pub fn chroma(frames: &[[f32; 2]], rate: u32) -> Option<Chroma> {
    if rate <= 220 {
        return None;
    }
    let window = usize::try_from((u64::from(rate) * 17).div_ceil(100))
        .ok()?
        .next_power_of_two();
    if frames.len() < window {
        return None;
    }
    let mut fft = Spectrum::new(window);
    let mut mono = vec![0.0; window];
    let mut peaks = Vec::new();
    let bin_hz = f64::from(rate) / window as f64;
    for frame in frames.windows(window).step_by(window / 2) {
        for (sample, &[left, right]) in mono.iter_mut().zip(frame) {
            *sample = 0.5 * left + 0.5 * right;
        }
        let power = mono.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / window as f64;
        if !power.is_finite() || power < RMS_GATE_POWER {
            continue;
        }
        let magnitudes = fft.magnitudes(&mono);
        let cutoff = magnitudes.iter().copied().fold(0.0, f64::max) * PEAK_RATIO;
        for (i, &[left, peak, right]) in magnitudes.array_windows().enumerate() {
            if peak < cutoff || peak <= left || peak <= right {
                continue;
            }
            let left = left.max(f64::MIN_POSITIVE).ln();
            let right = right.max(f64::MIN_POSITIVE).ln();
            let offset = 0.5 * (left - right) / (left + right - 2.0 * peak.ln());
            let hz = (i as f64 + 1.0 + offset) * bin_hz;
            if PEAK_BAND.contains(&hz) {
                peaks.push((69.0 + 12.0 * (hz / 440.0).log2(), peak));
            }
        }
    }
    if peaks.is_empty() {
        return None;
    }

    let (sin, cos) = peaks.iter().fold((0.0, 0.0), |(sin, cos), &(pitch, peak)| {
        let (y, x) = ((pitch - pitch.round()) * TAU).sin_cos();
        (sin + peak * y, cos + peak * x)
    });
    let tuning_cents = ((sin.atan2(cos) / TAU * 100.0).round() + 50.0).rem_euclid(100.0) - 50.0;
    let mut bins = [0.0; 12];
    for (pitch, peak) in peaks {
        let class = (pitch - tuning_cents / 100.0).round().rem_euclid(12.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the rounded pitch class is an integer in 0..12"
        )]
        let index = class as usize;
        bins[index] += peak;
    }
    let max = bins.iter().copied().fold(0.0, f64::max);
    Some(Chroma {
        bins: bins.map(|value| value / max),
        tuning_cents,
    })
}

fn centered(values: [f64; 12]) -> ([f64; 12], f64) {
    let mean = values.iter().sum::<f64>() / 12.0;
    let deviations = values.map(|value| value - mean);
    let norm = deviations
        .iter()
        .map(|value| value.powi(2))
        .sum::<f64>()
        .sqrt();
    (deviations, norm)
}

// Natural minor and the major a minor third up have the same pitch classes.
fn relative_major(root: u8, minor: bool) -> u8 {
    (root + if minor { 3 } else { 0 }) % 12
}

/// Ranks the 24 major and minor keys by Pearson correlation with their profiles.
/// An empty, single-class or flat histogram cannot establish a key.
pub fn estimate_key(bins: &[f64; 12]) -> Option<KeyEstimate> {
    if bins.iter().any(|&value| !value.is_finite() || value < 0.0)
        || bins.iter().filter(|&&value| value > 0.0).take(2).count() < 2
    {
        return None;
    }
    let max = bins.iter().copied().fold(0.0, f64::max);
    let (notes, norm) = centered(bins.map(|value| value / max));
    if norm == 0.0 {
        return None;
    }

    let profiles = [centered(MAJOR), centered(MINOR)];
    let mut ranked = Vec::with_capacity(24);
    for root in 0..12_u8 {
        for (minor, (profile, profile_norm)) in [false, true].into_iter().zip(&profiles) {
            // Sum in profile order so symmetric histograms tie bit for bit.
            let rotated = notes.iter().cycle().skip(usize::from(root));
            let dot = profile.iter().zip(rotated).map(|(x, y)| x * y).sum::<f64>();
            ranked.push((root, minor, dot / (norm * profile_norm) + 0.0));
        }
    }
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    let &(root, minor, score) = ranked.first()?;
    let &(_, _, rival) = ranked.iter().find(|&&(other, other_minor, _)| {
        relative_major(other, other_minor) != relative_major(root, minor)
    })?;
    let confidence = score.clamp(0.0, 1.0) * ((score - rival) / 0.15).clamp(0.0, 1.0);
    Some(KeyEstimate {
        root,
        minor,
        confidence: (confidence * 100.0).round() / 100.0,
        alternatives: ranked.into_iter().skip(1).take(3).collect(),
    })
}
