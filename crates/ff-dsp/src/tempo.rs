use serde::{Deserialize, Serialize};

const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 200.0;
const COMMON: std::ops::RangeInclusive<f64> = 80.0..=160.0;
const OCTAVE_TIE_MARGIN: f64 = 0.01;
// At 180 BPM the third aligns with the hop grid, but the full tempo does not.
// Linear interpolation can cost the full tempo about 17% of a strong match.
const THIRD_TIE_RATIO: f64 = 0.80;

/// Pulse and first transient in a decoded audio file.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TempoEstimate {
    /// Estimated tempo to the nearest tenth, if a steady pulse was found.
    pub bpm: Option<f64>,
    /// How strongly the pulse stands out from competing tempos, from 0 to 1.
    pub confidence: Option<f64>,
    /// Time of the first detected transient, independent of pulse strength.
    pub first_onset_s: Option<f64>,
}

/// Estimates one steady pulse from finite stereo PCM at its native sample rate.
/// A positive finite `near` limits the search to within a third of that tempo.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "lag counts and indices are bounded by the envelope hop and BPM range"
)]
pub fn estimate_tempo(frames: &[[f32; 2]], rate: u32, near: Option<f64>) -> TempoEstimate {
    if rate == 0 {
        return TempoEstimate::default();
    }
    let hop = rate.div_ceil(100) as usize;
    let hop_s = hop as f64 / f64::from(rate);
    let mut onsets = onset_envelope(frames, hop);
    let mut estimate = TempoEstimate {
        first_onset_s: onsets
            .iter()
            .position(|&rise| rise > 0.05)
            .map(|i| i as f64 * hop_s),
        ..TempoEstimate::default()
    };
    if estimate.first_onset_s.is_none() {
        return estimate;
    }

    let max_lag = (4.0 * 60.0 / (MIN_BPM * hop_s)).ceil() as usize + 4;
    let correlation = autocorrelation(&mut onsets, max_lag);
    let in_range = |bpm: f64| {
        (MIN_BPM..=MAX_BPM).contains(&bpm)
            && near.is_none_or(|hint| (bpm - hint).abs() <= hint / 3.0)
    };
    let lag = |bpm: f64| 60.0 / (bpm * hop_s);
    let score = |bpm: f64| {
        let period = lag(bpm);
        (at_lag(&correlation, period)
            + at_lag(&correlation, 2.0 * period)
            + at_lag(&correlation, 4.0 * period))
            / 3.0
    };
    let candidates = || {
        (600..=2000)
            .map(|step| f64::from(step) / 10.0)
            .filter(|&bpm| in_range(bpm))
    };
    let Some((peak, strength)) = candidates()
        .map(|bpm| (bpm, score(bpm)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return estimate;
    };

    // A wide exclusion around the winning peak avoids counting its shoulders.
    // A lag spanning two or three beats may describe the same pulse.
    let double = peak * 2.0;
    let aliases = [peak / 3.0, peak / 2.0, peak, double, peak * 3.0];
    // The winning half-tempo can also have the full tempo's third as a rival.
    let double_third =
        (in_range(double) && score(double) >= strength * THIRD_TIE_RATIO).then_some(double / 3.0);
    let rival = candidates()
        .filter(|bpm| {
            aliases
                .into_iter()
                .chain(double_third)
                .all(|p| (bpm / p - 1.0).abs() > 0.04)
        })
        .map(score)
        .fold(0.0, f64::max);
    if strength < 0.25 || strength - rival < 0.08 {
        return estimate;
    }

    // Fractional reads rank the pulses. The center of the four-beat peak
    // reduces the bias from hop quantization before rounding the winning BPM.
    let period = lag(peak);
    let longest = 4.0 * period;
    let bpm = 240.0 / (hop_s * peak_center(&correlation, longest));
    let bpm = if in_range(bpm) { bpm } else { peak };
    let triple = (bpm * 3.0).min(MAX_BPM);
    let bpm = if near.is_none()
        && bpm <= (MAX_BPM + 0.1) / 3.0
        && score(triple) >= strength * THIRD_TIE_RATIO
    {
        triple
    } else {
        bpm
    };
    let mut chosen = bpm;
    for alias in [bpm / 2.0, bpm * 2.0] {
        if in_range(alias)
            && near.map_or_else(
                || {
                    COMMON.contains(&alias)
                        && !COMMON.contains(&chosen)
                        && score(alias) >= strength - OCTAVE_TIE_MARGIN
                },
                |hint| (alias - hint).abs() < (chosen - hint).abs(),
            )
        {
            chosen = alias;
        }
    }
    estimate.bpm = Some((chosen * 10.0).round() / 10.0);
    estimate.confidence = Some((strength - rival) / (1.0 - rival));
    estimate
}

fn onset_envelope(frames: &[[f32; 2]], hop: usize) -> Vec<f64> {
    let mut energy: Vec<_> = frames
        .chunks(hop)
        .map(|chunk| {
            chunk
                .iter()
                .map(|&[l, r]| f64::from(f32::midpoint(l, r)).powi(2))
                .sum::<f64>()
                / chunk.len() as f64
        })
        .collect();
    let peak = energy.iter().copied().fold(0.0, f64::max);
    if peak == 0.0 {
        return energy;
    }
    let mut last = 0.0;
    for value in &mut energy {
        // Use a peak-relative floor so noise or tiny tails in a quiet hop
        // cannot produce as much onset strength as an actual attack.
        let log_energy = (10.0 * *value / peak).ln_1p();
        *value = (log_energy - last).max(0.0);
        last = log_energy;
    }
    energy
}

fn autocorrelation(onsets: &mut [f64], max_lag: usize) -> Vec<f64> {
    // Smooth across adjacent hops so a pulse between hops does not score
    // much lower than one landing exactly on a hop.
    let mut previous = 0.0;
    for i in 0..onsets.len() {
        let current = onsets[i];
        onsets[i] = previous + 2.0 * current + onsets.get(i + 1).copied().unwrap_or(0.0);
        previous = current;
    }
    let mean = onsets.iter().sum::<f64>() / onsets.len() as f64;
    for x in &mut *onsets {
        *x -= mean;
    }
    (0..=max_lag.min(onsets.len() / 2))
        .map(|lag| {
            let (product, power) = onsets
                .iter()
                .zip(&onsets[lag..])
                .fold((0.0, 0.0), |(product, power), (&x, &y)| {
                    (product + x * y, power + x * x + y * y)
                });
            if power > 0.0 {
                // Floating-point accumulation can push a perfect match past 1.
                (2.0 * product / power).clamp(-1.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "lag is nonnegative and bounded by the precomputed range"
)]
fn at_lag(correlation: &[f64], lag: f64) -> f64 {
    let lower = lag as usize;
    let a = correlation.get(lower).copied().unwrap_or(0.0);
    let b = correlation.get(lower + 1).copied().unwrap_or(0.0);
    a + lag.fract() * (b - a)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "four-beat lags are positive and bounded"
)]
fn peak_center(correlation: &[f64], lag: f64) -> f64 {
    let center = lag.round() as usize;
    let mut mass = 0.0;
    let mut moment = 0.0;
    for index in center.saturating_sub(3)..=center + 3 {
        let weight = correlation.get(index).copied().unwrap_or(0.0).max(0.0);
        mass += weight;
        moment += index as f64 * weight;
    }
    if mass > 0.0 { moment / mass } else { lag }
}
