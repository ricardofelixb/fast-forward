use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ClapSound, FileError, Lane, Project, document::next_id};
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
    pub(super) effects: EffectChain,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) automation: Vec<Lane>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct EffectChain(Vec<ReturnEffect>);

/// A built-in or CLAP effect in a return or master signal chain.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "EffectFile<Block, String, ClapSound>")]
pub enum ReturnEffect {
    /// A built-in track effect.
    Native {
        /// The effect and its parameters.
        block: Block,
        /// Whether the effect passes audio through unchanged.
        bypassed: bool,
    },
    /// A CLAP effect assignment.
    Clap {
        /// The project-wide insert ID.
        id: String,
        /// Whether the effect is bypassed.
        bypassed: bool,
        /// The plugin descriptor and saved state.
        sound: ClapSound,
    },
}

// Flatten native blocks to preserve the existing on-disk layout and field order.
// Share the representation between owned deserialization and borrowed serialization.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum EffectFile<B, I, S> {
    Native {
        #[serde(flatten)]
        block: B,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bypassed: bool,
    },
    Clap {
        id: I,
        kind: ClapTag,
        #[serde(default)]
        bypassed: bool,
        #[serde(flatten)]
        sound: S,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ClapTag {
    Clap,
}

impl From<EffectFile<Block, String, ClapSound>> for ReturnEffect {
    fn from(effect: EffectFile<Block, String, ClapSound>) -> Self {
        match effect {
            EffectFile::Native { block, bypassed } => Self::Native { block, bypassed },
            EffectFile::Clap {
                id,
                bypassed,
                sound,
                ..
            } => Self::Clap {
                id,
                bypassed,
                sound,
            },
        }
    }
}

impl Serialize for ReturnEffect {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let effect: EffectFile<&Block, &str, &ClapSound> = match self {
            Self::Native { block, bypassed } => EffectFile::Native {
                block,
                bypassed: *bypassed,
            },
            Self::Clap {
                id,
                bypassed,
                sound,
            } => EffectFile::Clap {
                id,
                kind: ClapTag::Clap,
                bypassed: *bypassed,
                sound,
            },
        };
        effect.serialize(serializer)
    }
}

impl ReturnEffect {
    /// Returns the effect ID.
    pub fn id(&self) -> &str {
        match self {
            Self::Native { block, .. } => block.id(),
            Self::Clap { id, .. } => id,
        }
    }

    /// Returns whether the effect is bypassed.
    pub fn bypassed(&self) -> bool {
        match self {
            Self::Native { bypassed, .. } | Self::Clap { bypassed, .. } => *bypassed,
        }
    }

    /// Returns the built-in block, if this is a native effect.
    pub fn block(&self) -> Option<&Block> {
        match self {
            Self::Native { block, .. } => Some(block),
            Self::Clap { .. } => None,
        }
    }

    /// Returns the assigned plugin, if this is a CLAP effect.
    pub fn clap(&self) -> Option<&ClapSound> {
        match self {
            Self::Native { .. } => None,
            Self::Clap { sound, .. } => Some(sound),
        }
    }
}

impl Return {
    /// Returns the bus automation lanes.
    pub fn automation(&self) -> &[Lane] {
        &self.automation
    }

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
    pub fn effects(&self) -> &[ReturnEffect] {
        self.effects.effects()
    }

    fn normalize(&mut self) -> Result<(), FileError> {
        let invalid = |detail| FileError::Mixer(format!("return {}: {detail}", self.id));
        if !VOLUME.contains(&self.volume_db) {
            return Err(invalid("volume must be from -60 to 6 dB"));
        }
        if !PAN.contains(&self.pan) {
            return Err(invalid("pan must be from -1 to 1"));
        }
        self.effects.normalize(&self.id)
    }
}

impl EffectChain {
    pub(super) fn effects(&self) -> &[ReturnEffect] {
        &self.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clap_target(&self, id: &str) -> Option<&ClapSound> {
        self.0.iter().find(|effect| effect.id() == id)?.clap()
    }

    pub(super) fn clap_target_mut(&mut self, id: &str) -> Option<&mut ClapSound> {
        match self.0.iter_mut().find(|effect| effect.id() == id)? {
            ReturnEffect::Clap { sound, .. } => Some(sound),
            ReturnEffect::Native { .. } => None,
        }
    }

    pub(super) fn add_effect(
        &mut self,
        kind: &str,
        id: Option<String>,
    ) -> Result<(), CommandError> {
        let block = new_effect(kind, id, &self.0)?;
        self.0.push(ReturnEffect::Native {
            block,
            bypassed: false,
        });
        Ok(())
    }

    pub(super) fn bypass_effect(&mut self, id: &str, on: bool) -> Result<(), CommandError> {
        let index = self.effect_index(id)?;
        match &mut self.0[index] {
            ReturnEffect::Native { bypassed, .. } | ReturnEffect::Clap { bypassed, .. } => {
                *bypassed = on;
            }
        }
        Ok(())
    }

    pub(super) fn move_effect(&mut self, id: &str, position: usize) -> Result<(), CommandError> {
        let from = self.effect_index(id)?;
        if !(1..=self.0.len()).contains(&position) {
            return Err(CommandError::new(
                "invalid_position",
                format!("effect position must be from 1 to {}.", self.0.len()),
                "Pass the final position in the chain, counting from 1.",
            ));
        }
        let effect = self.0.remove(from);
        self.0.insert(position - 1, effect);
        Ok(())
    }

    pub(super) fn remove_effect(&mut self, id: &str) -> Result<(), CommandError> {
        self.0.remove(self.effect_index(id)?);
        Ok(())
    }

    pub(super) fn set_effect(&mut self, path: &str, input: &Value) -> Result<(), CommandError> {
        let (id, parameter) = split_endpoint(path)?;
        let index = self.effect_index(id)?;
        let ReturnEffect::Native { block, .. } = &mut self.0[index] else {
            return Err(CommandError::new(
                "not_native_effect",
                format!("effect {id} is a CLAP effect."),
                "Use fast-forward plugin param set <id> to edit CLAP effect parameters.",
            ));
        };
        block.set_param(parameter, input)
    }

    fn effect_index(&self, id: &str) -> Result<usize, CommandError> {
        self.0
            .iter()
            .position(|effect| effect.id() == id)
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_block",
                    format!("unknown block {id:?} in the effect chain."),
                    "Use fast-forward mixer to list effects.",
                )
            })
    }

    pub(super) fn normalize(&mut self, owner: &str) -> Result<(), FileError> {
        let invalid = |detail| FileError::Mixer(format!("{owner}: {detail}"));
        let mut ids = BTreeSet::new();
        for effect in &mut self.0 {
            match effect {
                ReturnEffect::Native { block, .. } => {
                    if block.kind().spec().scope == "voice" {
                        return Err(invalid(format!(
                            "effect {} must be a track or bus effect",
                            block.id()
                        )));
                    }
                    Block::check_id(block.id())
                        .and_then(|()| block.normalize_params())
                        .map_err(|error| invalid(format!("effect {}: {error}", block.id())))?;
                }
                ReturnEffect::Clap { id, sound, .. } => sound.validate_id(id)?,
            }
            let id = effect.id();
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

fn new_effect(
    kind: &str,
    id: Option<String>,
    existing: &[ReturnEffect],
) -> Result<Block, CommandError> {
    let kind = parse_kind(kind)?;
    if kind.spec().scope == "voice" {
        return Err(CommandError::new(
            "invalid_effect",
            "effect chains take track and bus effects: drive, delay, reverb, chorus, eq, compressor",
            "Use fast-forward blocks to check effect kinds.",
        ));
    }
    Block::new(kind, id, existing.iter().map(ReturnEffect::id))
}

impl Project {
    pub(super) fn add_clap_bus_effect(
        &mut self,
        ret: Option<&str>,
        plugin: String,
    ) -> Result<String, CommandError> {
        let chain = match ret {
            Some(ret) => {
                let index = self.return_index(ret)?;
                &mut Arc::make_mut(&mut self.returns[index]).effects
            }
            None => &mut self.master.effects,
        };
        // Built-in effects on this bus may already use a custom i-prefixed ID.
        let id = loop {
            let id = next_id(&mut self.next_id.insert, 'i')?;
            if chain.effect_index(&id).is_err() {
                break id;
            }
        };
        chain.0.push(ReturnEffect::Clap {
            id: id.clone(),
            bypassed: false,
            sound: ClapSound::new(plugin),
        });
        Ok(id)
    }

    pub(super) fn add_return(
        &mut self,
        name: Option<String>,
        effect: Option<&str>,
    ) -> Result<String, CommandError> {
        let mut effects = Vec::new();
        if let Some(kind) = effect {
            let mut block = new_effect(kind, None, &[])?;
            if block.value("mix").is_some() {
                block.set_param("mix", &Value::from(1.0))?;
            }
            effects.push(ReturnEffect::Native {
                block,
                bypassed: false,
            });
        }
        let id = next_id(&mut self.next_id.ret, 'r')?;
        self.returns.push(Arc::new(Return {
            name: name.unwrap_or_else(|| id.clone()),
            id: id.clone(),
            volume_db: 0.0,
            pan: 0.0,
            muted: false,
            effects: EffectChain(effects),
            automation: Vec::new(),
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
