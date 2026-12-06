//! Single-window pitch estimation at the capture rate.

const MIN_HZ: f64 = 65.406_391_325_149_66; // MIDI 36
const SHORT_MIN_HZ: f64 = 261.625_565_300_598_6; // MIDI 60
const MAX_HZ: f64 = 1_046.502_261_202_394_5; // MIDI 84
pub(super) const MIN_CLARITY: f64 = 0.75;
pub(super) const MIN_RMS_DBFS: f64 = -60.0;
const MAX_RATE: u32 = 96_000;
const WINDOW_MS: u32 = 64;
pub(super) const MAX_WINDOW_FRAMES: usize = frames_at(MAX_RATE, WINDOW_MS);

const fn frames_at(rate: u32, ms: u32) -> usize {
    ((rate * ms + 500) / 1_000) as usize
}

/// A periodic component measured in a mono capture window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchEstimate {
    /// Estimated fundamental in hertz.
    pub hz: f64,
    /// One minus the YIN normalized difference, not a probability.
    pub clarity: f64,
    /// Window RMS in dBFS, where a constant sample of magnitude 1 is full scale.
    pub rms_dbfs: f64,
}

/// A deterministic estimator for one sustained pitch in MIDI 36 through 84.
///
/// The caller keeps the trailing window and advances it by one hop; this type
/// does not buffer samples, allocate during analysis, or track note state.
#[derive(Debug)]
pub struct PitchDetector {
    rate: f64,
    window: usize,
    hop: usize,
    first_lag: usize,
    last_short_lag: usize,
    last_lag: usize,
}

impl PitchDetector {
    /// Whether the detector can analyse this input rate without resampling.
    pub fn supports_rate(rate: u32) -> bool {
        (32_000..=MAX_RATE).contains(&rate)
    }

    /// Sets the actual input rate in Hz. Rates outside 32 to 96 kHz are unsupported.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the validated rate bounds the periods to small positive lags"
    )]
    pub fn new(rate: u32) -> Option<Self> {
        if !Self::supports_rate(rate) {
            return None;
        }
        let min_period = f64::from(rate) / MAX_HZ;
        let max_period = f64::from(rate) / MIN_HZ;
        Some(Self {
            rate: f64::from(rate),
            window: frames_at(rate, WINDOW_MS),
            hop: frames_at(rate, 10),
            first_lag: min_period.floor() as usize,
            last_short_lag: (f64::from(rate) / SHORT_MIN_HZ).ceil() as usize,
            last_lag: max_period.ceil() as usize,
        })
    }

    /// Length of a 64 ms window, rounded to the nearest input frame.
    pub fn window_frames(&self) -> usize {
        self.window
    }

    /// Step for a 10 ms hop, rounded to the nearest input frame.
    pub fn hop_frames(&self) -> usize {
        self.hop
    }

    // Keep both windows on the same hop grid, even with fractional frames per ms.
    pub(super) fn short_frames(&self) -> usize {
        self.window - 4 * self.hop
    }

    /// Estimates pitch from exactly one full trailing window of mono samples.
    /// C4 and above can use just the newest ~24 ms.
    /// Returns `None` for a wrong window size, nonfinite samples, or when no
    /// pitch meets the RMS and clarity floors of -60 dBFS and 0.75.
    pub fn estimate(&self, pcm: &[f32]) -> Option<PitchEstimate> {
        if pcm.len() != self.window || pcm.iter().any(|sample| !sample.is_finite()) {
            return None;
        }
        self.analyze(pcm)?.1
    }

    pub(super) fn analyze(&self, pcm: &[f32]) -> Option<(f64, Option<PitchEstimate>)> {
        let short = &pcm[pcm.len() - self.short_frames()..];
        let short_level = level(short)?;
        let short_pitch = self.in_window(short, short_level, self.last_short_lag);
        if short_pitch.is_some() || pcm.len() < self.window {
            return Some((short_level, short_pitch));
        }
        let long_level = level(pcm)?;
        let long_pitch = self.in_window(pcm, long_level, self.last_lag);
        Some((
            long_pitch.map_or(short_level, |pitch| pitch.rms_dbfs),
            long_pitch,
        ))
    }

    fn in_window(&self, pcm: &[f32], rms_dbfs: f64, last_lag: usize) -> Option<PitchEstimate> {
        if rms_dbfs < MIN_RMS_DBFS {
            return None;
        }
        let (period, clarity) = self.period(pcm, last_lag)?;
        Some(PitchEstimate {
            // Clamp so rounding at the inclusive endpoints stays in range.
            hz: (self.rate / period).clamp(MIN_HZ, MAX_HZ),
            clarity,
            rms_dbfs,
        })
    }

    fn period(&self, pcm: &[f32], last_lag: usize) -> Option<(f64, f64)> {
        // Compare the same number of pairs for every lag. Keep one sample
        // beyond the search interval on either side for the parabolic fit.
        let pivot = last_lag + 1;
        let tail = &pcm[pivot..];
        let mut cumulative = 0.0;
        let (mut left, mut center) = (0.0, 0.0);
        let mut best = None;
        for lag in 1..=pivot {
            let difference: f64 = tail
                .iter()
                .zip(&pcm[pivot - lag..])
                .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
                .sum();
            cumulative += difference;
            let right = if cumulative > 0.0 {
                1.0 - lag as f64 * difference / cumulative
            } else {
                0.0
            };
            let candidate = lag - 1;
            if candidate >= self.first_lag
                && center >= MIN_CLARITY
                && center >= left
                && center > right
                && best.is_none_or(|(_, clarity)| center > clarity)
            {
                let rise = center - left;
                let fall = center - right;
                let offset = 0.5 * (rise - fall) / (rise + fall);
                best = Some((candidate as f64 + offset, center));
            }
            // Noise can put several small peaks in one dip. Take the best of
            // that dip, not the first bump or a later octave multiple.
            if best.is_some() && right < MIN_CLARITY {
                break;
            }
            (left, center) = (center, right);
        }
        best
    }
}

fn level(pcm: &[f32]) -> Option<f64> {
    let energy: f64 = pcm.iter().map(|&sample| f64::from(sample).powi(2)).sum();
    // Keep digital silence finite for the noise tracker and status readout.
    energy
        .is_finite()
        .then(|| 10.0 * (energy / pcm.len() as f64).max(1e-12).log10())
}
