use std::ops::RangeInclusive;

use crate::{
    SAMPLE_RATE,
    automation::{AutomationFrame, BlockLanes},
    effects::Stereo,
    master::volume_gain_f64,
};

/// Controls for the stereo track compressor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorSettings {
    /// Hard-knee threshold in dBFS.
    pub threshold_db: f64,
    /// Input dB per output dB above the threshold. A ratio of 1 applies no compression.
    pub ratio: f64,
    /// Attack time constant in milliseconds.
    pub attack_ms: f64,
    /// Release time constant in milliseconds.
    pub release_ms: f64,
    /// Gain added in dB after compression. It does not affect detection or metering.
    pub makeup_db: f64,
}

pub(crate) fn automated_settings(
    base: CompressorSettings,
    lanes: &BlockLanes,
    time: AutomationFrame,
) -> CompressorSettings {
    let value = |name, base| lanes.value(name, time).unwrap_or(base);
    CompressorSettings {
        threshold_db: value("threshold", base.threshold_db),
        ratio: value("ratio", base.ratio),
        attack_ms: value("attack", base.attack_ms),
        release_ms: value("release", base.release_ms),
        makeup_db: value("makeup", base.makeup_db),
    }
}

impl CompressorSettings {
    /// Supported threshold range in dBFS.
    pub const THRESHOLD_DB: RangeInclusive<f64> = -60.0..=0.0;
    /// Supported input-to-output ratio range.
    pub const RATIO: RangeInclusive<f64> = 1.0..=20.0;
    /// Supported attack range in milliseconds.
    pub const ATTACK_MS: RangeInclusive<f64> = 0.1..=200.0;
    /// Supported release range in milliseconds.
    pub const RELEASE_MS: RangeInclusive<f64> = 5.0..=2000.0;
    /// Supported makeup gain range in dB.
    pub const MAKEUP_DB: RangeInclusive<f64> = 0.0..=24.0;

    fn bounded(self) -> Self {
        let default = Self::default();
        Self {
            threshold_db: bounded(self.threshold_db, Self::THRESHOLD_DB, default.threshold_db),
            ratio: bounded(self.ratio, Self::RATIO, default.ratio),
            attack_ms: bounded(self.attack_ms, Self::ATTACK_MS, default.attack_ms),
            release_ms: bounded(self.release_ms, Self::RELEASE_MS, default.release_ms),
            makeup_db: bounded(self.makeup_db, Self::MAKEUP_DB, default.makeup_db),
        }
    }
}

impl Default for CompressorSettings {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 0.0,
        }
    }
}

/// A stereo-linked, hard-knee peak compressor with no lookahead or latency.
///
/// Keep one instance per insert. Pass it one stereo frame at a time after the
/// track has generated audio, whether from an audio clip or a MIDI instrument.
/// Detection uses the higher absolute sample of the selected stereo frame.
/// Attack and release smooth the shared gain reduction in dB. After one time
/// constant, the reduction has moved about 63% of the way to its new target.
/// The processor holds only scalar state and does not allocate.
#[derive(Debug)]
pub struct Compressor {
    settings: CompressorSettings,
    rate: u32,
    threshold_gain: f64,
    slope: f64,
    attack: f64,
    release: f64,
    makeup_gain: f64,
    reduction_db: f64,
}

impl Compressor {
    /// Starts with no reduction. A zero sample rate uses the mixer sample rate.
    /// Finite settings clamp to the supported ranges; nonfinite settings use defaults.
    pub fn new(settings: CompressorSettings, rate: u32) -> Self {
        let rate = if rate == 0 { SAMPLE_RATE } else { rate };
        Self::with_reduction(settings, rate, 0.0)
    }

    fn with_reduction(settings: CompressorSettings, rate: u32, reduction_db: f64) -> Self {
        let settings = settings.bounded();
        Self {
            settings,
            rate,
            threshold_gain: volume_gain_f64(settings.threshold_db),
            slope: 1.0 - settings.ratio.recip(),
            attack: step_size(settings.attack_ms, rate),
            release: step_size(settings.release_ms, rate),
            makeup_gain: volume_gain_f64(settings.makeup_db),
            reduction_db,
        }
    }

    /// Updates controls with the same bounds as [`Self::new`], without resetting reduction.
    /// Makeup changes take effect on the next frame. Attack and release still govern reduction.
    pub fn set_settings(&mut self, settings: CompressorSettings) {
        *self = Self::with_reduction(settings, self.rate, self.reduction_db);
    }

    pub(crate) fn carry_reduction(&mut self, previous: &Self) {
        self.reduction_db = previous.reduction_db;
    }

    /// Returns the effective, bounded controls.
    pub const fn settings(&self) -> CompressorSettings {
        self.settings
    }

    /// Returns current gain reduction in nonpositive dB, before makeup gain.
    pub const fn reduction_db(&self) -> f64 {
        self.reduction_db
    }

    /// Applies the same gain to both channels of `main`.
    ///
    /// With `None`, detect from `main`. With `Some`, detect only from the supplied
    /// sidechain frame at the same sample position. Pass `Some([0.0; 2])` for a
    /// silent external source. Sidechain samples never enter the output.
    /// Nonfinite samples count as silence. Output can exceed 0 dBFS and only
    /// saturates at the finite bounds of `f32`.
    pub fn process(&mut self, main: Stereo, sidechain: Option<Stereo>) -> Stereo {
        let main = main.map(finite_sample);
        let [left, right] = sidechain.map_or(main, |key| key.map(finite_sample));
        let target = self.target_reduction(f64::from(left.abs().max(right.abs())));
        let step = if target < self.reduction_db {
            self.attack
        } else {
            self.release
        };
        self.reduction_db += (target - self.reduction_db) * step;
        let gain = if target == 0.0 && self.reduction_db > -1e-9 {
            // Finish the release once it is inaudible rather than keep a tiny tail.
            self.reduction_db = 0.0;
            self.makeup_gain
        } else {
            volume_gain_f64(self.reduction_db) * self.makeup_gain
        };
        main.map(|sample| scale(sample, gain))
    }

    fn target_reduction(&self, peak: f64) -> f64 {
        if peak <= self.threshold_gain || self.slope == 0.0 {
            return 0.0;
        }
        -20.0 * (peak / self.threshold_gain).log10() * self.slope
    }
}

fn bounded(value: f64, range: RangeInclusive<f64>, default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(*range.start(), *range.end())
    } else {
        default
    }
}

fn step_size(ms: f64, rate: u32) -> f64 {
    let samples = ms * 0.001 * f64::from(rate);
    -(-samples.recip()).exp_m1()
}

fn finite_sample(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

#[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
fn scale(sample: f32, gain: f64) -> f32 {
    let limit = f64::from(f32::MAX);
    (f64::from(sample) * gain).clamp(-limit, limit) as f32
}
