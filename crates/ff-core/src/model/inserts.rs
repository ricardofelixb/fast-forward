use std::{ops::RangeInclusive, sync::Arc};

use serde::{Deserialize, Serialize};

use super::{CommandError, FileError, Project, Track, document::next_id};
use crate::registry::id_number;

// Match the control ranges and starting values of ff-dsp's EQ and compressor.
// The EQ processor also checks the frequency ceiling for the actual sample rate.
/// Number of independently adjustable bands in a track EQ.
pub const EQ_BAND_COUNT: u8 = 4;
pub(crate) const EQ_FREQUENCY_HZ: RangeInclusive<f64> = 20.0..=20_000.0;
pub(crate) const EQ_GAIN_DB: RangeInclusive<f64> = -24.0..=24.0;
pub(crate) const EQ_Q: RangeInclusive<f64> = 0.1..=12.0;
pub(crate) const THRESHOLD_DB: RangeInclusive<f64> = -60.0..=0.0;
pub(crate) const RATIO: RangeInclusive<f64> = 1.0..=20.0;
pub(crate) const ATTACK_MS: RangeInclusive<f64> = 0.1..=200.0;
pub(crate) const RELEASE_MS: RangeInclusive<f64> = 5.0..=2000.0;
pub(crate) const MAKEUP_DB: RangeInclusive<f64> = 0.0..=24.0;

/// The effect types supported by the track insert chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertKind {
    /// A parametric multiband equalizer.
    Eq,
    /// A stereo compressor with a selectable detector source.
    Compressor,
}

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
const FLAT_BANDS: [EqBand; EQ_BAND_COUNT as usize] = [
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
    fn invalid(self) -> Option<&'static str> {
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
    fn invalid(self) -> Option<&'static str> {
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

/// The settings belonging to an insert, including its effect type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum InsertEffect {
    /// A parametric equalizer.
    Eq {
        /// Bands in processing order, independent of their frequencies.
        bands: [EqBand; EQ_BAND_COUNT as usize],
    },
    /// A stereo compressor.
    Compressor {
        /// Level and timing controls.
        #[serde(flatten)]
        settings: CompressorSettings,
        /// Source of the detector signal.
        detector: DetectorSource,
    },
}

impl InsertEffect {
    fn invalid(&self) -> Option<&'static str> {
        match self {
            Self::Eq { bands } => bands.iter().find_map(|band| band.invalid()),
            Self::Compressor { settings, .. } => settings.invalid(),
        }
    }
}

/// One effect in a track's ordered insert chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub(super) id: String,
    bypassed: bool,
    #[serde(flatten)]
    effect: InsertEffect,
}

impl Insert {
    /// Project-wide stable identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether the insert is bypassed without removing it from the chain.
    pub const fn bypassed(&self) -> bool {
        self.bypassed
    }

    /// Effect type and settings.
    pub const fn effect(&self) -> &InsertEffect {
        &self.effect
    }

    fn uses_detector(&self, track: &str) -> bool {
        matches!(&self.effect, InsertEffect::Compressor { detector: DetectorSource::Track(source), .. } if source == track)
    }
}

impl Track {
    /// Returns inserts in signal order.
    pub fn inserts(&self) -> &[Insert] {
        &self.inserts
    }

    pub(super) fn move_insert(&mut self, id: &str, position: usize) -> Result<(), CommandError> {
        let from = self.insert_index(id)?;
        if !(1..=self.inserts.len()).contains(&position) {
            return Err(CommandError::new(
                "invalid_position",
                format!("insert position must be from 1 to {}.", self.inserts.len()),
                "Pass the final position in this track's chain, counting from 1.",
            ));
        }
        let insert = self.inserts.remove(from);
        self.inserts.insert(position - 1, insert);
        Ok(())
    }

    pub(super) fn remove_insert(&mut self, id: &str) -> Result<(), CommandError> {
        let index = self.insert_index(id)?;
        self.inserts.remove(index);
        Ok(())
    }

    pub(super) fn bypass_insert(&mut self, id: &str, on: bool) -> Result<(), CommandError> {
        let index = self.insert_index(id)?;
        self.inserts[index].bypassed = on;
        Ok(())
    }

    pub(super) fn edit_eq(
        &mut self,
        id: &str,
        band: u8,
        shape: Option<EqShape>,
        frequency_hz: Option<f64>,
        gain_db: Option<f64>,
        q: Option<f64>,
    ) -> Result<(), CommandError> {
        let index = self.insert_index(id)?;
        let InsertEffect::Eq { bands } = &mut self.inserts[index].effect else {
            return Err(wrong_kind(id, "EQ"));
        };
        let band = &mut bands[usize::from(band - 1)]; // Command::validate checks the 1-based range.
        let shape = shape.unwrap_or_else(|| band.kind.shape());
        if q.is_some() && shape != EqShape::Peak {
            return Err(invalid_setting("Q is only available for a peak band"));
        }
        let kind = match shape {
            EqShape::LowShelf => EqBandKind::LowShelf,
            EqShape::Peak => EqBandKind::Peak {
                q: q.or_else(|| band.kind.q()).unwrap_or(DEFAULT_Q),
            },
            EqShape::HighShelf => EqBandKind::HighShelf,
        };
        let updated = EqBand {
            kind,
            frequency_hz: frequency_hz.unwrap_or(band.frequency_hz),
            gain_db: gain_db.unwrap_or(band.gain_db),
        };
        if let Some(message) = updated.invalid() {
            return Err(invalid_setting(message));
        }
        *band = updated;
        Ok(())
    }

    fn insert_index(&self, id: &str) -> Result<usize, CommandError> {
        self.inserts
            .iter()
            .position(|insert| insert.id == id)
            .ok_or_else(|| {
                CommandError::new(
                    "insert_not_found",
                    format!("{} has no insert {id}.", self.id()),
                    "Use ff track insert list to find inserts on the track.",
                )
            })
    }
}

impl Project {
    pub(super) fn add_insert(
        &mut self,
        track: &str,
        kind: InsertKind,
    ) -> Result<String, CommandError> {
        self.track_index(track)?;
        let id = next_id(&mut self.next_id.insert, 'i')?;
        self.track_mut(track)?.inserts.push(Insert {
            id: id.clone(),
            bypassed: false,
            effect: match kind {
                InsertKind::Eq => InsertEffect::Eq { bands: FLAT_BANDS },
                InsertKind::Compressor => InsertEffect::Compressor {
                    settings: CompressorSettings::default(),
                    detector: DetectorSource::Internal,
                },
            },
        });
        Ok(id)
    }

    pub(super) fn edit_compressor(
        &mut self,
        track: &str,
        id: &str,
        source: Option<DetectorSource>,
        update: impl FnOnce(&mut CompressorSettings),
    ) -> Result<(), CommandError> {
        if let Some(DetectorSource::Track(detector)) = &source
            && !self.is_external_detector(track, detector)
        {
            return Err(CommandError::new(
                "invalid_detector",
                format!("{detector} is not an external detector track for {track}."),
                "Pass internal or the ID of a different existing track.",
            ));
        }
        let track = self.track_mut(track)?;
        let index = track.insert_index(id)?;
        let InsertEffect::Compressor { settings, detector } = &mut track.inserts[index].effect
        else {
            return Err(wrong_kind(id, "compressor"));
        };
        let mut updated = *settings;
        update(&mut updated);
        if let Some(message) = updated.invalid() {
            return Err(invalid_setting(message));
        }
        *settings = updated;
        if let Some(source) = source {
            *detector = source;
        }
        Ok(())
    }

    fn is_external_detector(&self, owner: &str, source: &str) -> bool {
        owner != source && self.tracks.iter().any(|track| track.id() == source)
    }

    pub(super) fn clear_insert_detectors(&mut self, removed: &str) {
        for track in &mut self.tracks {
            if track
                .inserts
                .iter()
                .any(|insert| insert.uses_detector(removed))
            {
                for insert in &mut Arc::make_mut(track).inserts {
                    if let InsertEffect::Compressor { detector, .. } = &mut insert.effect
                        && matches!(detector, DetectorSource::Track(source) if source == removed)
                    {
                        *detector = DetectorSource::Internal;
                    }
                }
            }
        }
    }

    pub(super) fn validate_inserts(&self, track: &Track) -> Result<(), FileError> {
        for insert in &track.inserts {
            if let Some(message) = insert.effect.invalid() {
                return Err(FileError::Data(message));
            }
            if let InsertEffect::Compressor {
                detector: DetectorSource::Track(source),
                ..
            } = &insert.effect
                && !self.is_external_detector(track.id(), source)
            {
                return Err(FileError::Data(
                    "compressor detector must reference a different existing track",
                ));
            }
        }
        Ok(())
    }
}

fn wrong_kind(id: &str, expected: &str) -> CommandError {
    CommandError::new(
        "wrong_insert_kind",
        format!("insert {id} does not accept {expected} settings."),
        "Use ff track insert list to check the insert's kind.",
    )
}

fn invalid_setting(message: &str) -> CommandError {
    CommandError::new(
        "invalid_argument",
        format!("{message}."),
        "Use ff commands to check the accepted insert settings.",
    )
}
