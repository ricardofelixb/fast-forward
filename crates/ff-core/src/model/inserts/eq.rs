use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::{CommandError, invalid_setting};

// Match ff-dsp's EQ controls. The processor checks the ceiling at the actual sample rate.
/// Number of independently adjustable bands in a track EQ.
pub const EQ_BAND_COUNT: u8 = 4;
pub(crate) const EQ_FREQUENCY_HZ: RangeInclusive<f64> = 20.0..=20_000.0;
pub(crate) const EQ_GAIN_DB: RangeInclusive<f64> = -24.0..=24.0;
pub(crate) const EQ_Q: RangeInclusive<f64> = 0.1..=12.0;

/// A selectable filter shape for a track EQ band.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqShape {
    /// Boosts or cuts below the band's frequency.
    LowShelf,
    /// Boosts or cuts around the band's frequency.
    Peak,
    /// Boosts or cuts above the band's frequency.
    HighShelf,
}

/// The filter shape and, for a peak, the bandwidth control.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EqBandKind {
    /// Low shelf with a fixed slope.
    LowShelf,
    /// Parametric band with adjustable width.
    Peak {
        /// Quality factor; higher values give a narrower band.
        q: f64,
    },
    /// High shelf with a fixed slope.
    HighShelf,
}

/// The sample-rate-independent settings for one EQ band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    /// Filter shape and bandwidth.
    #[serde(flatten)]
    pub kind: EqBandKind,
    /// Peak centre or shelf midpoint, in Hz.
    pub frequency_hz: f64,
    /// Boost or cut, in dB.
    pub gain_db: f64,
}

const DEFAULT_Q: f64 = 1.0;
pub(super) const FLAT_BANDS: [EqBand; EQ_BAND_COUNT as usize] = [
    EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 100.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::Peak { q: DEFAULT_Q },
        frequency_hz: 400.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::Peak { q: DEFAULT_Q },
        frequency_hz: 1500.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 3000.0,
        gain_db: 0.0,
    },
];

impl EqBandKind {
    const fn shape(self) -> EqShape {
        match self {
            Self::LowShelf => EqShape::LowShelf,
            Self::Peak { .. } => EqShape::Peak,
            Self::HighShelf => EqShape::HighShelf,
        }
    }

    const fn q(self) -> Option<f64> {
        match self {
            Self::Peak { q } => Some(q),
            Self::LowShelf | Self::HighShelf => None,
        }
    }
}

impl EqBand {
    pub(super) fn edit(
        &mut self,
        shape: Option<EqShape>,
        frequency_hz: Option<f64>,
        gain_db: Option<f64>,
        q: Option<f64>,
    ) -> Result<(), CommandError> {
        let shape = shape.unwrap_or_else(|| self.kind.shape());
        if q.is_some() && shape != EqShape::Peak {
            return Err(invalid_setting("Q is only available for a peak band"));
        }
        let kind = match shape {
            EqShape::LowShelf => EqBandKind::LowShelf,
            EqShape::Peak => EqBandKind::Peak {
                q: q.or_else(|| self.kind.q()).unwrap_or(DEFAULT_Q),
            },
            EqShape::HighShelf => EqBandKind::HighShelf,
        };
        let updated = Self {
            kind,
            frequency_hz: frequency_hz.unwrap_or(self.frequency_hz),
            gain_db: gain_db.unwrap_or(self.gain_db),
        };
        if let Some(message) = updated.invalid() {
            return Err(invalid_setting(message));
        }
        *self = updated;
        Ok(())
    }

    pub(super) fn invalid(self) -> Option<&'static str> {
        if !EQ_FREQUENCY_HZ.contains(&self.frequency_hz) {
            Some("EQ frequency must be from 20 to 20000 Hz")
        } else if !EQ_GAIN_DB.contains(&self.gain_db) {
            Some("EQ gain must be from -24 to 24 dB")
        } else if self.kind.q().is_some_and(|q| !EQ_Q.contains(&q)) {
            Some("EQ Q must be from 0.1 to 12")
        } else {
            None
        }
    }
}
