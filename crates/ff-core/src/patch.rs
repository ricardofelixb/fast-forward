use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    BlockKind, BlockParamType, CommandError, FACTORY_SAMPLES, NOTE_VELOCITY, Pitch, VOICE_OUTPUT,
    block_catalog, model::valid_audio_path,
};

mod file;

const MAX_BLOCKS: usize = 32;
pub(crate) const INIT: &str = "init";

/// The embedded read-only default patch.
pub fn init_patch() -> &'static Patch {
    &factory_patches()[0]
}

/// The embedded read-only patches, with the default patch first.
pub fn factory_patches() -> &'static [Patch] {
    static PATCHES: LazyLock<[Patch; 6]> = LazyLock::new(|| {
        [
            include_str!("../../../patches/init.json"),
            include_str!("../../../patches/warm-pad.json"),
            include_str!("../../../patches/sub-bass.json"),
            include_str!("../../../patches/pluck.json"),
            include_str!("../../../patches/lead.json"),
            include_str!("../../../patches/keys.json"),
        ]
        .map(|data| serde_json::from_str(data).expect("the embedded factory patch is valid"))
    });
    &*PATCHES
}

/// A validated graph of voice and track blocks and cables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PatchData")]
pub struct Patch {
    pub(crate) name: String,
    blocks: Vec<Block>,
    cables: Vec<Cable>,
}

/// A block and the parameters explicitly set on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    id: String,
    kind: BlockKind,
    #[serde(default)]
    params: BTreeMap<String, Value>,
}

impl Block {
    /// Identifier inside the patch.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Block kind in the catalog.
    pub fn kind(&self) -> BlockKind {
        self.kind
    }

    /// The effective parameter, including its default, if editable.
    pub fn value(&self, name: &str) -> Option<Value> {
        self.params.get(name).cloned().or_else(|| {
            self.kind
                .spec()
                .params
                .iter()
                .find(|param| param.name == name)?
                .ty
                .default_value()
        })
    }

    /// Returns this sampler's nonempty sample reference, if set.
    pub fn sample(&self) -> Option<&str> {
        self.params
            .get("sample")?
            .as_str()
            .filter(|s| !s.is_empty())
    }

    pub(crate) fn new(
        kind: BlockKind,
        id: Option<String>,
        blocks: &[Self],
    ) -> Result<Self, CommandError> {
        let taken = |id: &str| blocks.iter().any(|block| block.id == id);
        let id = id.unwrap_or_else(|| {
            (1..=blocks.len() + 1)
                .map(|n| format!("{}{n}", kind.spec().name))
                .find(|id| !taken(id))
                .expect("one more numbered ID than existing blocks leaves a free ID")
        });
        Self::check_id(&id)?;
        if taken(&id) {
            return Err(CommandError::new(
                "duplicate_block",
                format!("block {id:?} already exists"),
                "Pass a different block ID or omit --id.",
            ));
        }
        Ok(Self {
            id,
            kind,
            params: BTreeMap::new(),
        })
    }

    pub(crate) fn check_id(id: &str) -> Result<(), CommandError> {
        check_name("block ID", id)?;
        for endpoint in [NOTE_VELOCITY, VOICE_OUTPUT] {
            if id == endpoint_block(endpoint) {
                return Err(invalid(format!(
                    "block ID {id:?} is reserved for the built-in endpoint {endpoint}"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn normalize_params(&mut self) -> Result<(), CommandError> {
        for (name, input) in std::mem::take(&mut self.params) {
            let value = self.parse_param(&name, &input)?;
            self.params.insert(name, value);
        }
        Ok(())
    }

    pub(crate) fn set_param(&mut self, name: &str, input: &Value) -> Result<(), CommandError> {
        let value = self.parse_param(name, input)?;
        self.params.insert(name.into(), value);
        Ok(())
    }
}

/// A directed connection, optionally scaled for parameter modulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cable {
    /// Source endpoint, such as `osc1.out`.
    pub from: String,
    /// Target endpoint, such as `filter1.in`.
    pub to: String,
    /// Modulation depth. Audio and CV inputs have no amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<f64>,
}

#[derive(Deserialize)]
struct PatchData {
    name: String,
    blocks: Vec<Block>,
    cables: Vec<Cable>,
}

impl TryFrom<PatchData> for Patch {
    type Error = CommandError;

    fn try_from(data: PatchData) -> Result<Self, Self::Error> {
        check_name("patch name", &data.name)?;
        let mut patch = Self::empty(data.name);
        for block in data.blocks {
            let id = block.id;
            patch.add_block(block.kind, Some(id.clone()))?;
            for (param, value) in block.params {
                patch.set_param(&format!("{id}.{param}"), &value)?;
            }
        }
        for cable in data.cables {
            patch.add_cable(cable.from, cable.to, cable.amount)?;
        }
        Ok(patch)
    }
}

impl Patch {
    /// Patch name used by tracks.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Blocks in creation order.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Cables in creation order.
    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    /// Whether any signal is connected to the built-in output.
    pub fn reaches_output(&self) -> bool {
        self.cables.iter().any(|cable| cable.to == VOICE_OUTPUT)
    }

    pub(crate) const fn empty(name: String) -> Self {
        Self {
            name,
            blocks: Vec::new(),
            cables: Vec::new(),
        }
    }

    pub(crate) fn block_index(&self, id: &str) -> Result<usize, CommandError> {
        self.blocks
            .iter()
            .position(|block| block.id == id)
            .ok_or_else(|| {
                invalid(format!(
                    "unknown block {id:?}. Blocks: {}",
                    choices(self.blocks.iter().map(|block| block.id.as_str()))
                ))
            })
    }

    pub(crate) fn add_block(
        &mut self,
        kind: BlockKind,
        id: Option<String>,
    ) -> Result<(), CommandError> {
        if self.blocks.len() >= MAX_BLOCKS {
            return Err(invalid("a patch can have at most 32 blocks"));
        }
        let block = Block::new(kind, id, &self.blocks).map_err(|error| {
            if error.code() == "duplicate_block" {
                invalid(error.to_string())
            } else {
                error
            }
        })?;
        self.blocks.push(block);
        Ok(())
    }

    pub(crate) fn remove_block(&mut self, id: &str) -> Result<(), CommandError> {
        self.blocks.remove(self.block_index(id)?);
        self.cables.retain(|cable| {
            (cable.from == NOTE_VELOCITY || endpoint_block(&cable.from) != id)
                && (cable.to == VOICE_OUTPUT || endpoint_block(&cable.to) != id)
        });
        Ok(())
    }

    pub(crate) fn set_param(&mut self, path: &str, input: &Value) -> Result<(), CommandError> {
        let (id, name) = split_endpoint(path)?;
        let index = self.block_index(id)?;
        self.blocks[index].set_param(name, input)
    }
}

impl Block {
    fn parse_param(&self, name: &str, input: &Value) -> Result<Value, CommandError> {
        let mut editable = self
            .kind
            .spec()
            .params
            .iter()
            .filter(|param| !matches!(param.ty, BlockParamType::Modulation));
        let spec = editable
            .clone()
            .find(|param| param.name == name)
            .ok_or_else(|| {
                invalid(format!(
                    "unknown parameter {name:?}. Parameters: {}",
                    choices(editable.by_ref().map(|param| param.name))
                ))
            })?;
        let text = input.as_str();
        let number = || input.as_f64().or_else(|| text?.parse().ok());
        let range = |min: f64, max: f64| {
            let unit = if spec.unit.is_empty() {
                String::new()
            } else {
                format!(" {}", spec.unit)
            };
            invalid(format!("{name} must be between {min} and {max}{unit}"))
        };
        let value = match spec.ty {
            BlockParamType::Float { min, max, .. } => Value::from(
                number()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| range(min, max))?,
            ),
            BlockParamType::Integer { min, max, .. } => {
                let pitch = || {
                    if self.kind == BlockKind::Sampler && name == "key" {
                        text?
                            .parse::<Pitch>()
                            .ok()
                            .map(|pitch| f64::from(pitch.midi()))
                    } else {
                        None
                    }
                };
                let n = number()
                    .or_else(pitch)
                    .filter(|n| n.is_finite() && n.fract() == 0.0)
                    .ok_or_else(|| {
                        invalid(format!("{name} must be an integer from {min} to {max}"))
                    })?;
                if !(f64::from(min)..=f64::from(max)).contains(&n) {
                    return Err(range(f64::from(min), f64::from(max)));
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "the integer and its bounds were checked"
                )]
                let n = n as i32;
                Value::from(n)
            }
            BlockParamType::Choice { values, .. } => {
                Value::from(text.filter(|s| values.contains(s)).ok_or_else(|| {
                    invalid(format!("{name} must be one of {}", values.join(", ")))
                })?)
            }
            BlockParamType::Sample { .. } => Value::from(parse_sample(text)?),
            BlockParamType::Modulation => {
                unreachable!("the editable lookup excludes modulation-only ports")
            }
        };
        Ok(value)
    }
}

fn parse_sample(text: Option<&str>) -> Result<&str, CommandError> {
    if let Some(value) = text {
        if let Some(name) = value.strip_prefix("factory:") {
            if !FACTORY_SAMPLES.contains(&name) {
                return Err(CommandError::new(
                    "unknown_sample",
                    format!(
                        "no factory sample {name:?}. Samples: {}",
                        choices(FACTORY_SAMPLES.iter().copied())
                    ),
                    "Use a listed factory sample or ff sample set PATCH BLOCK FILE.",
                ));
            }
            return Ok(value);
        }
        if value.is_empty() || (valid_audio_path(value) && !value.contains('\\')) {
            return Ok(value);
        }
    }
    Err(CommandError::new(
        "invalid_command",
        "sample must be empty, a factory reference, or a relative path with / separators, no .. component and at most 255 bytes.",
        "Use ff sample set PATCH BLOCK FILE to copy a sample into the project.",
    ))
}

impl Patch {
    fn port_block<'a>(
        &self,
        endpoint: &'a str,
        builtin: &str,
    ) -> Result<(&'a str, &'a str, BlockKind), CommandError> {
        let with_builtin = |error| invalid(format!("{error}. Built-in port: {builtin}"));
        let (id, port) = split_endpoint(endpoint).map_err(with_builtin)?;
        let index = self.block_index(id).map_err(with_builtin)?;
        Ok((id, port, self.blocks[index].kind))
    }

    pub(crate) fn add_cable(
        &mut self,
        from: String,
        to: String,
        amount: Option<f64>,
    ) -> Result<(), CommandError> {
        let source_scope = if from == NOTE_VELOCITY {
            "voice"
        } else {
            let (id, port, kind) = self.port_block(&from, NOTE_VELOCITY)?;
            let spec = kind.spec();
            if !spec.outputs.contains(&port) {
                return Err(port_error(
                    &from,
                    "output",
                    id,
                    spec.outputs.iter().copied(),
                ));
            }
            spec.scope
        };
        let modulation = if to == VOICE_OUTPUT {
            false
        } else {
            let (id, port, kind) = self.port_block(&to, VOICE_OUTPUT)?;
            let spec = kind.spec();
            if source_scope == "track" && spec.scope == "voice" {
                return Err(invalid(format!(
                    "cannot connect {from} (track scope) to {to} (voice scope): voice blocks run before track blocks"
                )));
            }
            let mods = spec
                .params
                .iter()
                .filter(|param| param.modulation.is_some())
                .map(|param| param.name);
            if mods.clone().any(|name| name == port) {
                true
            } else if spec.inputs.contains(&port) {
                false
            } else {
                return Err(port_error(
                    &to,
                    "input",
                    id,
                    spec.inputs.iter().copied().chain(mods),
                ));
            }
        };
        if !modulation && amount.is_some() {
            return Err(invalid("--amount is not valid on an audio input"));
        }
        if amount.is_some_and(|value| !value.is_finite()) {
            return Err(invalid("amount must be finite"));
        }
        if self
            .cables
            .iter()
            .any(|cable| cable.from == from && cable.to == to)
        {
            return Err(invalid(format!("cable {from} -> {to} already exists")));
        }
        if from != NOTE_VELOCITY && to != VOICE_OUTPUT {
            let source = endpoint_block(&from);
            let target = endpoint_block(&to);
            if let Some(path) = self.path(target, source, &mut BTreeSet::new()) {
                return Err(invalid(format!(
                    "cable {from} -> {to} closes a loop: {source} -> {}",
                    path.join(" -> ")
                )));
            }
        }
        self.cables.push(Cable {
            from,
            to,
            amount: modulation.then(|| amount.unwrap_or(1.0)),
        });
        Ok(())
    }

    fn path<'a>(
        &'a self,
        from: &'a str,
        target: &str,
        seen: &mut BTreeSet<&'a str>,
    ) -> Option<Vec<&'a str>> {
        if from == target {
            return Some(vec![from]);
        }
        if !seen.insert(from) {
            return None;
        }
        self.cables
            .iter()
            .filter(|cable| {
                cable.from != NOTE_VELOCITY
                    && cable.to != VOICE_OUTPUT
                    && endpoint_block(&cable.from) == from
            })
            .find_map(|cable| {
                let mut path = self.path(endpoint_block(&cable.to), target, seen)?;
                path.insert(0, from);
                Some(path)
            })
    }

    pub(crate) fn remove_cable(&mut self, from: &str, to: &str) -> Result<(), CommandError> {
        let index = self
            .cables
            .iter()
            .position(|cable| cable.from == from && cable.to == to)
            .ok_or_else(|| invalid(format!("no cable {from} -> {to}")))?;
        self.cables.remove(index);
        Ok(())
    }
}

pub(crate) fn split_endpoint(path: &str) -> Result<(&str, &str), CommandError> {
    path.split_once('.')
        .ok_or_else(|| invalid(format!("expected block.port, got {path:?}")))
}

fn endpoint_block(endpoint: &str) -> &str {
    endpoint
        .split_once('.')
        .expect("a validated endpoint has a port")
        .0
}

fn port_error(
    endpoint: &str,
    direction: &str,
    block: &str,
    ports: impl Iterator<Item = &'static str>,
) -> CommandError {
    let ports = ports
        .map(|port| format!("{block}.{port}"))
        .collect::<Vec<_>>()
        .join(", ");
    invalid(format!(
        "{endpoint:?} is not an {direction} port. Ports: {}",
        if ports.is_empty() { "none" } else { &ports }
    ))
}

pub(crate) fn parse_kind(name: &str) -> Result<BlockKind, CommandError> {
    block_catalog()
        .iter()
        .find(|spec| spec.name == name)
        .map(|spec| spec.kind)
        .ok_or_else(|| {
            invalid(format!(
                "unknown block kind {name:?}. Kinds: {}",
                choices(block_catalog().iter().map(|spec| spec.name))
            ))
        })
}

pub(crate) fn choices<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let list = items.collect::<Vec<_>>().join(", ");
    if list.is_empty() { "none".into() } else { list }
}

pub(crate) fn check_name(label: &str, name: &str) -> Result<(), CommandError> {
    if (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        Ok(())
    } else {
        Err(invalid(format!(
            "{label} must be 1 to 32 lowercase letters, digits or hyphens"
        )))
    }
}

pub(crate) fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new(
        "invalid_patch",
        message,
        "Use ff patch show or ff blocks to check the graph.",
    )
}
