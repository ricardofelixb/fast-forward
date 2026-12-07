use serde::{Deserialize, Serialize};

const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 200.0;
const COMMON: std::ops::RangeInclusive<f64> = 80.0..=160.0;
const OCTAVE_TIE_MARGIN: f64 = 0.03;
const BEAT_MULTIPLES: [f64; 3] = [1.0, 2.0, 4.0];
const PEAK_RADIUS: usize = 3;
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
    let score = |bpm: f64| pulse_score(&correlation, lag(bpm));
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

    if strength < 0.25 {
        return estimate;
    }
    // Use the longest complete peak to reduce hop quantization error.
    let bpm = BEAT_MULTIPLES
        .into_iter()
        .rev()
        .find_map(|beats| {
            peak_center(&correlation, beats * lag(peak))
                .map(|center| 60.0 * beats / (hop_s * center))
        })
        .filter(|&bpm| in_range(bpm))
        .unwrap_or(peak);
    let triple = (bpm * 3.0).min(MAX_BPM);
    let supported_triple = (near.is_none()
        && bpm <= (MAX_BPM + 0.1) / 3.0
        && score(triple) >= strength * THIRD_TIE_RATIO)
        .then_some(triple);

    // A wide exclusion around the winning peak avoids counting its shoulders.
    let double = peak * 2.0;
    let aliases = [peak / 3.0, peak / 2.0, peak, double, peak * 3.0];
    // A supported fast pulse can have both its half and third in the search.
    let double_third =
        (in_range(double) && score(double) >= strength * THIRD_TIE_RATIO).then_some(double / 3.0);
    let rival = candidates()
        .filter(|bpm| {
            aliases
                .into_iter()
                .chain(double_third)
                .chain(supported_triple.map(|pulse| pulse / 2.0))
                .all(|p| (bpm / p - 1.0).abs() > 0.04)
        })
        .map(score)
        .fold(0.0, f64::max);
    if strength - rival < 0.08 {
        return estimate;
    }

    let bpm = supported_triple.unwrap_or(bpm);
    // A supported third can already outscore the fast pulse due to hop
    // alignment. Require a closer tie before also preferring its half.
    let third = bpm / 3.0;
    let octave_margin = if in_range(third) && score(third) >= strength * THIRD_TIE_RATIO {
        0.01
    } else {
        OCTAVE_TIE_MARGIN
    };
    let mut chosen = bpm;
    for alias in [bpm / 2.0, bpm * 2.0] {
        if in_range(alias)
            && near.map_or_else(
                || {
                    COMMON.contains(&alias)
                        && !COMMON.contains(&chosen)
                        && score(alias) >= strength - octave_margin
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
    // Smooth energy before rectifying so a held bass note's ripple does not
    // become a train of onsets. Broader attacks also lose less correlation
    // between lag bins. Use only past and current hops to preserve the lead-in.
    let mut previous = [0.0; 4];
    for value in &mut energy {
        let [a, b, c, d] = previous;
        previous = [*value, a, b, c];
        *value = (*value + 4.0 * a + 6.0 * b + 4.0 * c + d) / 16.0;
    }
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
    // Leave room to refine a peak on the half-file boundary.
    let limit = (onsets.len() / 2 + PEAK_RADIUS).min(onsets.len() - 1);
    (0..=max_lag.min(limit))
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

fn pulse_score(correlation: &[f64], period: f64) -> f64 {
    let last_lag = (correlation.len() - 1) as f64;
    let (sum, count) = BEAT_MULTIPLES
        .map(|beats| beats * period)
        .into_iter()
        .filter(|&lag| lag <= last_lag)
        .fold((0.0, 0_u32), |(sum, count), lag| {
            (sum + at_lag(correlation, lag), count + 1)
        });
    // One usable lag is not enough to distinguish a pulse from an alias.
    if count < 2 {
        0.0
    } else {
        sum / f64::from(count)
    }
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
fn peak_center(correlation: &[f64], lag: f64) -> Option<f64> {
    let center = lag.round() as usize;
    let start = center.checked_sub(PEAK_RADIUS)?;
    let window = correlation.get(start..=center + PEAK_RADIUS)?;
    let mut mass = 0.0;
    let mut moment = 0.0;
    for (offset, value) in window.iter().enumerate() {
        let weight = value.max(0.0);
        mass += weight;
        moment += (start + offset) as f64 * weight;
    }
    (mass > 0.0).then(|| moment / mass)
}
