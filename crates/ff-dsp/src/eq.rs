//! Stereo parametric equalizer for track inserts.

use std::fmt;

use crate::effects::Stereo;

/// An invalid equalizer setting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EqError {
    /// The sample rate is outside 8,000 to 384,000 Hz.
    SampleRate,
}

impl fmt::Display for EqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EQ sample rate must be in 8000..=384000 Hz")
    }
}

impl std::error::Error for EqError {}

/// Validated equalizer settings for a particular sample rate.
#[derive(Clone, Copy, Debug)]
pub struct EqSettings {
    _rate: u32,
}

impl EqSettings {
    /// Prepares a unity-gain equalizer at `rate` Hz.
    ///
    /// # Errors
    /// Returns [`EqError::SampleRate`] unless `rate` is in 8,000 to 384,000 Hz.
    pub fn flat(rate: u32) -> Result<Self, EqError> {
        if (8_000..=384_000).contains(&rate) {
            Ok(Self { _rate: rate })
        } else {
            Err(EqError::SampleRate)
        }
    }
}

/// A stereo insert equalizer with no added latency.
#[derive(Debug)]
pub struct Equalizer {
    _settings: EqSettings,
}

impl Equalizer {
    /// Starts with the given settings and no audio history.
    pub const fn new(settings: EqSettings) -> Self {
        Self {
            _settings: settings,
        }
    }

    /// Processes one stereo frame without allocating.
    pub const fn process(&mut self, input: Stereo) -> Stereo {
        input
    }
}
