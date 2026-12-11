//! Offline measurement of a single settled pitch.

use crate::{effects::Stereo, frames, pitch, shift::resample};

const RATE: u32 = 8_000;
const HOP_SECONDS: f64 = 0.010;
const MAX_SPREAD: f64 = 50.0; // cents

/// A stable periodic component measured across successive windows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fundamental {
    /// Unrounded fundamental in hertz.
    pub hz: f64,
    /// Periodicity discounted by disagreement across the run, not a probability.
    pub confidence: f64,
}

/// Measures up to two seconds from the first audible onset, excluding its attack.
#[must_use]
pub fn estimate_fundamental(pcm: &[Stereo], rate: u32) -> Option<Fundamental> {
    let onset_hop = frames(HOP_SECONDS, rate);
    if onset_hop == 0 {
        return None;
    }
    // Use stereo RMS so stray hiss peaks do not start the two-second search.
    let onset = pcm.chunks(onset_hop).position(|hop| {
        pitch::level(hop.as_flattened()).is_some_and(|dbfs| dbfs >= pitch::MIN_RMS_DBFS)
    })? * onset_hop;
    let bounded = &pcm[onset..][..frames(2.0, rate).min(pcm.len() - onset)];
    let audio = (rate > RATE).then(|| resample(bounded, f64::from(RATE) / f64::from(rate)));
    let (audio, rate) = audio
        .as_deref()
        .map_or((bounded, rate), |audio| (audio, RATE));
    let mono: Vec<_> = audio
        .get(frames(0.020, rate)..)?
        .iter()
        .map(|[l, r]| 0.5 * l + 0.5 * r)
        .collect();
    // Allow the fit to straddle the A0/C6 endpoints.
    let first = frames(1.0 / 1080.0, rate).max(1);
    let last = frames(1.0 / 27.3, rate);
    let window = frames(0.120, rate); // Over three cycles of A0.
    let hop = frames(HOP_SECONDS, rate);
    if last <= first || window <= last + 1 {
        return None;
    }
    let estimates: Vec<_> = mono
        .windows(window)
        .step_by(hop)
        .map(|pcm| {
            // A padded click or short burst is not a sustained window.
            let tail_level = pitch::level(&pcm[window - hop..])?;
            if tail_level < pitch::MIN_RMS_DBFS {
                return None;
            }
            let (period, clarity) = pitch::period(pcm, first, last, true)?;
            Some((1200.0 * (f64::from(rate) / period).log2(), clarity))
        })
        .collect();
    stable_run(&estimates)
}

fn stable_run(estimates: &[Option<(f64, f64)>]) -> Option<Fundamental> {
    let mut best = 0..0;
    let mut best_clarity = 0.0;
    let mut spread = 0.0;
    for start in 0..estimates.len().saturating_sub(2) {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut sum = 0.0;
        for (i, (cents, clarity)) in estimates[start..]
            .iter()
            .copied()
            .map_while(|pitch| pitch)
            .enumerate()
        {
            low = low.min(cents);
            high = high.max(cents);
            if high - low > MAX_SPREAD {
                break;
            }
            sum += clarity;
            let len = i + 1;
            if len >= 3 && (len > best.len() || (len == best.len() && sum > best_clarity)) {
                best = start..start + len;
                best_clarity = sum;
                spread = high - low;
            }
        }
    }
    if best.is_empty() {
        return None;
    }
    let mut notes: Vec<_> = estimates[best]
        .iter()
        .flatten()
        .map(|&(cents, _)| cents)
        .collect();
    notes.sort_by(f64::total_cmp);
    let median = f64::midpoint(notes[(notes.len() - 1) / 2], notes[notes.len() / 2]);
    Some(Fundamental {
        hz: 2.0_f64.powf(median / 1200.0),
        confidence: (best_clarity / notes.len() as f64 * (1.0 - spread / 100.0)).clamp(0.0, 1.0),
    })
}
