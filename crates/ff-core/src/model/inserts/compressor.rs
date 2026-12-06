use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::registry::id_number;

// Match the control ranges and defaults of ff-dsp's compressor.
pub(crate) const THRESHOLD_DB: RangeInclusive<f64> = -60.0..=0.0;
pub(crate) const RATIO: RangeInclusive<f64> = 1.0..=20.0;
pub(crate) const ATTACK_MS: RangeInclusive<f64> = 0.1..=200.0;
pub(crate) const RELEASE_MS: RangeInclusive<f64> = 5.0..=2000.0;
pub(crate) const MAKEUP_DB: RangeInclusive<f64> = 0.0..=24.0;

/// Controls for the stereo track compressor, independent of its detector source.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompressorSettings {
    /// Threshold in dBFS.
    pub threshold_db: f64,
    /// Ratio of input dB to output dB above the threshold.
    pub ratio: f64,
    /// Attack time in milliseconds.
    pub attack_ms: f64,
    /// Release time in milliseconds.
    pub release_ms: f64,
    /// Gain applied after compression, in dB.
    pub makeup_db: f64,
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

impl CompressorSettings {
    pub(super) fn invalid(self) -> Option<&'static str> {
        [
            (
                THRESHOLD_DB,
                self.threshold_db,
                "compressor threshold must be from -60 to 0 dBFS",
            ),
            (RATIO, self.ratio, "compressor ratio must be from 1 to 20"),
            (
                ATTACK_MS,
                self.attack_ms,
                "compressor attack must be from 0.1 to 200 ms",
            ),
            (
                RELEASE_MS,
                self.release_ms,
                "compressor release must be from 5 to 2000 ms",
            ),
            (
                MAKEUP_DB,
                self.makeup_db,
                "compressor makeup gain must be from 0 to 24 dB",
            ),
        ]
        .into_iter()
        .find_map(|(range, value, message)| (!range.contains(&value)).then_some(message))
    }
}

/// The signal used to drive a compressor's gain reduction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum DetectorSource {
    /// Detect the same signal that the compressor processes.
    Internal,
    /// Detect the signal from another track, identified by stable ID.
    Track(String),
}

impl TryFrom<String> for DetectorSource {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value == "internal" {
            Ok(Self::Internal)
        } else if id_number(&value, 't').is_some() {
            Ok(Self::Track(value))
        } else {
            Err("expected internal or a track ID such as t1")
        }
    }
}

impl From<DetectorSource> for String {
    fn from(value: DetectorSource) -> Self {
        match value {
            DetectorSource::Internal => "internal".into(),
            DetectorSource::Track(track) => track,
        }
    }
}
