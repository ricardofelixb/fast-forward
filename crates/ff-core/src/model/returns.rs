use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{FileError, Project, document::next_id};
use crate::{
    Block, CommandError,
    patch::{parse_kind, split_endpoint},
    registry::{PAN, VOLUME, id_number},
};

/// A shared track-effect chain and its mixer settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Return {
    id: String,
    name: String,
    pub(super) volume_db: f64,
    pub(super) pan: f64,
    pub(super) muted: bool,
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

    pub(super) fn add_effect(
        &mut self,
        kind: &str,
        id: Option<String>,
    ) -> Result<(), CommandError> {
        self.effects.push(new_effect(kind, id, &self.effects)?);
        Ok(())
    }

    pub(super) fn remove_effect(&mut self, id: &str) -> Result<(), CommandError> {
        self.effects.remove(self.effect_index(id)?);
        Ok(())
    }

    pub(super) fn set_effect(&mut self, path: &str, input: &Value) -> Result<(), CommandError> {
        let (id, parameter) = split_endpoint(path)?;
        let index = self.effect_index(id)?;
        self.effects[index].set_param(parameter, input)
    }

    fn effect_index(&self, id: &str) -> Result<usize, CommandError> {
        self.effects
            .iter()
            .position(|effect| effect.id() == id)
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_block",
                    format!("unknown block {id:?} on {}.", self.id),
                    "Use fast-forward mixer to list return effects.",
                )
            })
    }

    fn normalize(&mut self) -> Result<(), FileError> {
        let invalid = |detail| FileError::Mixer(format!("return {}: {detail}", self.id));
        if !VOLUME.contains(&self.volume_db) {
            return Err(invalid("volume must be from -60 to 6 dB".into()));
        }
        if !PAN.contains(&self.pan) {
            return Err(invalid("pan must be from -1 to 1".into()));
        }
        let mut ids = BTreeSet::new();
        for block in &mut self.effects {
            let id = block.id();
            if block.kind().spec().scope != "track" {
                return Err(invalid(format!("effect {id} must be a track effect")));
            }
            Block::check_id(id)
                .and_then(|()| block.normalize_params())
                .map_err(|error| invalid(format!("effect {}: {error}", block.id())))?;
            let id = block.id();
            if !ids.insert(id) {
                return Err(invalid(format!("duplicate effect {id}")));
            }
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

fn new_effect(kind: &str, id: Option<String>, existing: &[Block]) -> Result<Block, CommandError> {
    let kind = parse_kind(kind)?;
    if kind.spec().scope != "track" {
        return Err(CommandError::new(
            "invalid_effect",
            "returns take track effects: drive, delay, reverb, chorus",
            "Use fast-forward blocks to check effect kinds.",
        ));
    }
    Block::new(kind, id, existing)
}

impl Project {
    pub(super) fn add_return(
        &mut self,
        name: Option<String>,
        effect: Option<&str>,
    ) -> Result<String, CommandError> {
        let mut effects = Vec::new();
        if let Some(kind) = effect {
            let mut block = new_effect(kind, None, &[])?;
            block.set_param("mix", &Value::from(1.0))?;
            effects.push(block);
        }
        let id = next_id(&mut self.next_id.ret, 'r')?;
        self.returns.push(Arc::new(Return {
            name: name.unwrap_or_else(|| id.clone()),
            id: id.clone(),
            volume_db: 0.0,
            pan: 0.0,
            muted: false,
            effects,
        }));
        Ok(id)
    }

    pub(super) fn remove_return(&mut self, id: &str) -> Result<(), CommandError> {
        self.returns.remove(self.return_index(id)?);
        for track in &mut self.tracks {
            if let Some(index) = track.sends.iter().position(|send| send.ret == id) {
                Arc::make_mut(track).sends.remove(index);
            }
        }
        Ok(())
    }

    /// Looks up a return by project ID.
    ///
    /// # Errors
    /// Returns `unknown_return` if the ID is not in the project.
    pub fn return_bus(&self, id: &str) -> Result<&Arc<Return>, CommandError> {
        self.return_index(id).map(|index| &self.returns[index])
    }

    fn return_index(&self, id: &str) -> Result<usize, CommandError> {
        self.returns
            .iter()
            .position(|ret| ret.id == id)
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_return",
                    format!("unknown return {id}."),
                    "Use fast-forward mixer to list returns.",
                )
            })
    }

    pub(super) fn return_mut(&mut self, id: &str) -> Result<&mut Return, CommandError> {
        let index = self.return_index(id)?;
        Ok(Arc::make_mut(&mut self.returns[index]))
    }

    pub(super) fn set_send(
        &mut self,
        track: &str,
        ret: String,
        level_db: f64,
    ) -> Result<(), CommandError> {
        let track = self.track_index(track)?;
        let target = self.return_index(&ret)?;
        let sends = &mut Arc::make_mut(&mut self.tracks[track]).sends;
        let mut index = 0;
        for earlier in &self.returns[..target] {
            if sends.get(index).is_some_and(|send| send.ret == earlier.id) {
                index += 1;
            }
        }
        if let Some(send) = sends.get_mut(index).filter(|send| send.ret == ret) {
            send.level_db = level_db;
        } else {
            sends.insert(index, Send { ret, level_db });
        }
        Ok(())
    }

    pub(super) fn remove_send(&mut self, track: &str, ret: &str) -> Result<(), CommandError> {
        let sends = &mut self.track_mut(track)?.sends;
        let index = sends
            .iter()
            .position(|send| send.ret == ret)
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_send",
                    format!("no send from {track} to {ret}."),
                    "Use fast-forward mixer to list sends.",
                )
            })?;
        sends.remove(index);
        Ok(())
    }

    pub(super) fn normalize_returns(&mut self) -> Result<(), FileError> {
        let mut order = BTreeMap::new();
        for (index, ret) in self.returns.iter_mut().enumerate() {
            if id_number(&ret.id, 'r').is_none_or(|id| id >= self.next_id.ret) {
                return Err(FileError::Mixer(format!("invalid return ID {}", ret.id)));
            }
            let ret = Arc::make_mut(ret);
            ret.normalize()?;
            if order.insert(ret.id.as_str(), index).is_some() {
                return Err(FileError::Mixer(format!("duplicate return {}", ret.id)));
            }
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
