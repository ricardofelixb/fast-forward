//! Comparison-only `McLeod` calculation. It never ships with the detector.

use super::{MIN_CLARITY, MIN_RMS, hz};

pub(super) struct McLeod {
    rate: f64,
    first_lag: usize,
    last_lag: usize,
    scores: Vec<f64>,
}

impl McLeod {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "supported sample rates give small positive lags"
    )]
    pub(super) fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        let first_lag = (rate / hz(84.0)).floor() as usize;
        let last_lag = (rate / hz(36.0)).ceil() as usize;
        Self {
            rate,
            first_lag,
            last_lag,
            scores: vec![0.0; last_lag + 2],
        }
    }

    pub(super) fn estimate(&mut self, pcm: &[f32]) -> Option<f64> {
        let energy = |sample: f32| f64::from(sample).powi(2);
        let total = pcm.iter().copied().map(energy).sum::<f64>();
        let rms_dbfs = (total / pcm.len() as f64).sqrt().log10() * 20.0;
        if rms_dbfs < MIN_RMS {
            return None;
        }

        // NSDF uses the energy of both overlapping spans. Update that energy
        // at each lag, and calculate the matching dot product directly.
        let mut paired_energy = 2.0 * total;
        self.scores[0] = 1.0;
        for (lag, score) in self.scores.iter_mut().enumerate().skip(1) {
            paired_energy -= energy(pcm[lag - 1]) + energy(pcm[pcm.len() - lag]);
            let dot: f64 = pcm
                .iter()
                .zip(&pcm[lag..])
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum();
            *score = 2.0 * dot / paired_energy;
        }

        // Take one peak per positive lobe after the first negative score.
        // Keep only in-range peaks, then select the first near the strongest.
        let mut offset = self.scores.iter().position(|&score| score <= 0.0)?;
        let mut peaks = Vec::new();
        for lobe in self.scores[offset..].split(|&score| score <= 0.0) {
            if let Some((i, &score)) = lobe.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
                let lag = offset + i;
                if (self.first_lag..=self.last_lag).contains(&lag) {
                    peaks.push((lag, score));
                }
            }
            offset += lobe.len() + 1;
        }
        let strongest = peaks.iter().map(|&(_, score)| score).fold(0.0, f64::max);
        let (lag, peak) = peaks
            .into_iter()
            .find(|&(_, score)| score >= MIN_CLARITY.max(strongest * 0.9))?;
        let left = self.scores[lag - 1];
        let right = self.scores[lag + 1];
        let offset = 0.5 * (right - left) / (2.0 * peak - left - right);
        let refined = (lag as f64 + offset.clamp(-0.5, 0.5))
            .clamp(self.rate / hz(84.0), self.rate / hz(36.0));
        Some(self.rate / refined)
    }
}
