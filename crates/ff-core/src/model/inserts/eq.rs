use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize, de};

use super::{CommandError, invalid_setting};

// Match ff-dsp's EQ controls. The processor checks the ceiling at the actual sample rate.
/// Number of independently adjustable bands in a track EQ.
pub const EQ_BAND_COUNT: u8 = 8;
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
    /// Attenuates frequencies below the corner.
    HighPass,
    /// Attenuates frequencies above the corner.
    LowPass,
}

impl EqShape {
    /// Whether the shape uses a slope instead of gain.
    pub const fn is_pass(self) -> bool {
        matches!(self, Self::HighPass | Self::LowPass)
    }
}

/// The filter shape and its shape-specific control.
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
    /// High-pass filter with an adjustable slope.
    HighPass {
        /// Attenuation in dB per octave.
        slope_db: u8,
    },
    /// Low-pass filter with an adjustable slope.
    LowPass {
        /// Attenuation in dB per octave.
        slope_db: u8,
    },
}

/// The sample-rate-independent settings for one EQ band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    /// Filter shape and its shape-specific control.
    #[serde(flatten)]
    pub kind: EqBandKind,
    /// Peak centre, shelf midpoint or pass filter's -3 dB corner, in Hz.
    pub frequency_hz: f64,
    /// Boost or cut in dB. Pass filters store zero.
    pub gain_db: f64,
}

const DEFAULT_Q: f64 = 1.0;
const DEFAULT_SLOPE_DB: u8 = 24;
pub(super) const FLAT_BANDS: [EqBand; EQ_BAND_COUNT as usize] = [
    EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 80.0,
        gain_db: 0.0,
    },
    flat_peak(160.0),
    flat_peak(320.0),
    flat_peak(640.0),
    flat_peak(1_280.0),
    flat_peak(2_560.0),
    flat_peak(5_120.0),
    EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 10_000.0,
        gain_db: 0.0,
    },
];

const fn flat_peak(frequency_hz: f64) -> EqBand {
    EqBand {
        kind: EqBandKind::Peak { q: DEFAULT_Q },
        frequency_hz,
        gain_db: 0.0,
    }
}

pub(super) fn deserialize_bands<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<[EqBand; EQ_BAND_COUNT as usize], D::Error> {
    let bands = Vec::<EqBand>::deserialize(deserializer)?;
    match bands.len() {
        4 => {
            let mut expanded = FLAT_BANDS;
            expanded[..4].copy_from_slice(&bands);
            Ok(expanded)
        }
        _ => bands.try_into().map_err(|bands: Vec<EqBand>| {
            de::Error::invalid_length(bands.len(), &"four or eight EQ bands")
        }),
    }
}

impl EqBandKind {
    /// The shape, without its bandwidth or slope.
    pub const fn shape(self) -> EqShape {
        match self {
            Self::LowShelf => EqShape::LowShelf,
            Self::Peak { .. } => EqShape::Peak,
            Self::HighShelf => EqShape::HighShelf,
            Self::HighPass { .. } => EqShape::HighPass,
            Self::LowPass { .. } => EqShape::LowPass,
        }
    }

    const fn q(self) -> Option<f64> {
        if let Self::Peak { q } = self {
            Some(q)
        } else {
            None
        }
    }

    /// Supported high-pass and low-pass slopes, in dB per octave.
    pub const SLOPES_DB: [u8; 3] = [12, 24, 48];

    /// The slope in dB per octave, if this is a pass filter.
    pub const fn slope(self) -> Option<u8> {
        match self {
            Self::HighPass { slope_db } | Self::LowPass { slope_db } => Some(slope_db),
            _ => None,
        }
    }
}

impl EqBand {
    pub(in crate::model) fn edit(
        &mut self,
        shape: Option<EqShape>,
        frequency_hz: Option<f64>,
        gain_db: Option<f64>,
        q: Option<f64>,
        slope_db: Option<u8>,
    ) -> Result<(), CommandError> {
        let previous_shape = self.kind.shape();
        let shape = shape.unwrap_or(previous_shape);
        if q.is_some() && shape != EqShape::Peak {
            return Err(invalid_setting("Q is only available for a peak band"));
        }
        if gain_db.is_some() && shape.is_pass() {
            return Err(invalid_setting(
                "Gain is not available for a high-pass or low-pass band",
            ));
        }
        if slope_db.is_some() && !shape.is_pass() {
            return Err(invalid_setting(
                "Slope is only available for a high-pass or low-pass band",
            ));
        }
        let slope_db = slope_db
            .or_else(|| self.kind.slope().filter(|_| shape == previous_shape))
            .unwrap_or(DEFAULT_SLOPE_DB);
        let kind = match shape {
            EqShape::LowShelf => EqBandKind::LowShelf,
            EqShape::Peak => EqBandKind::Peak {
                q: q.or_else(|| self.kind.q()).unwrap_or(DEFAULT_Q),
            },
            EqShape::HighShelf => EqBandKind::HighShelf,
            EqShape::HighPass => EqBandKind::HighPass { slope_db },
            EqShape::LowPass => EqBandKind::LowPass { slope_db },
        };
        let updated = Self {
            kind,
            frequency_hz: frequency_hz.unwrap_or(self.frequency_hz),
            gain_db: if shape.is_pass() {
                0.0
            } else {
                gain_db.unwrap_or(self.gain_db)
            },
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
        } else if self.kind.shape().is_pass() && self.gain_db != 0.0 {
            Some("Gain is not available for a high-pass or low-pass band")
        } else if self
            .kind
            .slope()
            .is_some_and(|slope| !EqBandKind::SLOPES_DB.contains(&slope))
        {
            Some("EQ slope must be 12, 24 or 48 dB per octave")
        } else if !EQ_GAIN_DB.contains(&self.gain_db) {
            Some("EQ gain must be from -24 to 24 dB")
        } else if self.kind.q().is_some_and(|q| !EQ_Q.contains(&q)) {
            Some("EQ Q must be from 0.1 to 12")
        } else {
            None
        }
    }
}
