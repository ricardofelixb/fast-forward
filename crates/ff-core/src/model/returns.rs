use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use super::{FileError, Project};
use crate::{
    Block,
    registry::{PAN, VOLUME, id_number},
};

/// A shared track-effect chain and its mixer settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Return {
    id: String,
    name: String,
    volume_db: f64,
    pan: f64,
    muted: bool,
    effects: Vec<Block>,
}

impl Return {
    /// Returns the stable return identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the strip name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the strip gain in decibels.
    pub fn volume_db(&self) -> f64 {
        self.volume_db
    }

    /// Returns the stereo position from hard left (-1) to hard right (1).
    pub fn pan(&self) -> f64 {
        self.pan
    }

    /// Returns whether the strip is muted.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Returns the effects in signal processing order.
    pub fn effects(&self) -> &[Block] {
        &self.effects
    }

    fn validate(&self) -> Result<(), FileError> {
        let invalid = |detail| FileError::Mixer(format!("return {}: {detail}", self.id));
        if !VOLUME.contains(&self.volume_db) {
            return Err(invalid("volume must be from -60 to 6 dB".into()));
        }
        if !PAN.contains(&self.pan) {
            return Err(invalid("pan must be from -1 to 1".into()));
        }
        let mut ids = BTreeSet::new();
        for block in &self.effects {
            let id = block.id();
            if block.kind().spec().scope != "track" {
                return Err(invalid(format!("effect {id} must be a track effect")));
            }
            if !ids.insert(id) {
                return Err(invalid(format!("duplicate effect {id}")));
            }
            Block::check_id(id)
                .and_then(|()| block.validate_params())
                .map_err(|error| invalid(format!("effect {id}: {error}")))?;
        }
        Ok(())
    }
}

/// A track's post-fader contribution to a return.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Send {
    #[serde(rename = "return")]
    ret: String,
    level_db: f64,
}

impl Send {
    /// Returns the destination strip ID.
    pub fn return_id(&self) -> &str {
        &self.ret
    }

    /// Returns the send gain in decibels.
    pub fn level_db(&self) -> f64 {
        self.level_db
    }
}

impl Project {
    pub(super) fn normalize_returns(&mut self) -> Result<(), FileError> {
        let mut order = BTreeMap::new();
        for (index, ret) in self.returns.iter().enumerate() {
            if !id_number(&ret.id, 'r').is_some_and(|id| id < self.next_id.ret) {
                return Err(FileError::Mixer(format!("invalid return ID {}", ret.id)));
            }
            if order.insert(ret.id.as_str(), index).is_some() {
                return Err(FileError::Mixer(format!("duplicate return {}", ret.id)));
            }
            ret.validate()?;
        }
        for track in &mut self.tracks {
            let track = Arc::make_mut(track);
            let mut seen = BTreeSet::new();
            for send in &track.sends {
                let invalid = |detail| {
                    FileError::Mixer(format!("{} send to {}: {detail}", track.id, send.ret))
                };
                if !order.contains_key(send.ret.as_str()) {
                    return Err(invalid("return does not exist"));
                }
                if !seen.insert(&send.ret) {
                    return Err(invalid("duplicate send"));
                }
                if !VOLUME.contains(&send.level_db) {
                    return Err(invalid("level must be from -60 to 6 dB"));
                }
            }
            track
                .sends
                .sort_unstable_by_key(|send| order[send.ret.as_str()]);
        }
        Ok(())
    }
}
