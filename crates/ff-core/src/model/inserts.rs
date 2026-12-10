use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{ClapSound, CommandError, FileError, Project, Track, document::next_id};

mod compressor;
mod eq;
pub(crate) use compressor::{ATTACK_MS, MAKEUP_DB, RATIO, RELEASE_MS, THRESHOLD_DB};
pub use compressor::{CompressorSettings, DetectorSource};
use eq::FLAT_BANDS;
pub use eq::{EQ_BAND_COUNT, EqBand, EqBandKind, EqShape};
pub(crate) use eq::{EQ_FREQUENCY_HZ, EQ_GAIN_DB, EQ_Q};

/// The effect types supported by the track insert chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertKind {
    /// A parametric multiband equalizer.
    Eq,
    /// A stereo compressor with a selectable detector source.
    Compressor,
    /// An external CLAP effect.
    Clap,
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
    /// An external CLAP effect and its saved state.
    Clap(ClapSound),
}

/// One effect in a track's ordered insert chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    id: String,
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

    /// Returns the CLAP sound assigned to an insert on this track.
    pub fn clap_insert(&self, id: &str) -> Option<&ClapSound> {
        let insert = self.inserts.iter().find(|insert| insert.id() == id)?;
        match insert.effect() {
            InsertEffect::Clap(sound) => Some(sound),
            _ => None,
        }
    }

    pub(super) fn clap_insert_mut(&mut self, id: &str) -> Option<&mut ClapSound> {
        let insert = self.inserts.iter_mut().find(|insert| insert.id() == id)?;
        match &mut insert.effect {
            InsertEffect::Clap(sound) => Some(sound),
            _ => None,
        }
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
        // Command::validate checks the 1-based range.
        bands[usize::from(band - 1)].edit(shape, frequency_hz, gain_db, q)
    }

    fn insert_index(&self, id: &str) -> Result<usize, CommandError> {
        self.inserts
            .iter()
            .position(|insert| insert.id == id)
            .ok_or_else(|| {
                CommandError::new(
                    "insert_not_found",
                    format!("{} has no insert {id}.", self.id()),
                    "Use fast-forward track insert list to find inserts on the track.",
                )
            })
    }
}

impl Project {
    pub(super) fn add_insert(
        &mut self,
        track: &str,
        kind: InsertKind,
        plugin: Option<String>,
    ) -> Result<String, CommandError> {
        let index = self.track_index(track)?;
        let id = next_id(&mut self.next_id.insert, 'i')?;
        Arc::make_mut(&mut self.tracks[index]).inserts.push(Insert {
            id: id.clone(),
            bypassed: false,
            effect: match kind {
                InsertKind::Eq => InsertEffect::Eq { bands: FLAT_BANDS },
                InsertKind::Compressor => InsertEffect::Compressor {
                    settings: CompressorSettings::default(),
                    detector: DetectorSource::Internal,
                },
                InsertKind::Clap => InsertEffect::Clap(ClapSound::new(
                    plugin.expect("validated CLAP insert add has a plugin ID"),
                )),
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
            let invalid = match &insert.effect {
                InsertEffect::Eq { bands } => bands.iter().find_map(|band| band.invalid()),
                InsertEffect::Compressor { settings, detector } => settings.invalid().or_else(|| {
                    matches!(detector, DetectorSource::Track(source) if !self.is_external_detector(track.id(), source))
                        .then_some("compressor detector must reference a different existing track")
                }),
                InsertEffect::Clap(sound) => {
                    sound.validate_id(insert.id())?;
                    None
                }
            };
            if let Some(message) = invalid {
                return Err(FileError::Data(message));
            }
        }
        Ok(())
    }
}

fn wrong_kind(id: &str, expected: &str) -> CommandError {
    CommandError::new(
        "wrong_insert_kind",
        format!("insert {id} does not accept {expected} settings."),
        "Use fast-forward track insert list to check the insert's kind.",
    )
}

fn invalid_setting(message: &str) -> CommandError {
    CommandError::new(
        "invalid_argument",
        format!("{message}."),
        "Use fast-forward commands to check the accepted insert settings.",
    )
}
