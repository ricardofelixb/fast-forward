use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;

use super::{
    CompressorSettings, EQ_BAND_COUNT, EqBand, EqBandKind, FileError, InsertEffect, Master,
    Project, Return, Track, TrackKind,
    inserts::{EQ_FREQUENCY_HZ, EQ_GAIN_DB, EQ_Q},
};
use crate::{
    Block, BlockKind, BlockParamType, CatalogPayload, ClapSound, CommandError, Patch, Ticks,
    registry::{LIMITER_GAIN, PAN, VOLUME, id_number},
};

/// Reason a block parameter cannot be written to a timeline lane.
/// `None` means the parameter can be automated.
pub fn block_automation_limit(kind: BlockKind, name: &str) -> Option<&'static str> {
    let Some(param) = kind.spec().params.iter().find(|param| param.name == name) else {
        return Some("Not a block parameter");
    };
    match (kind, name, param.ty) {
        (_, _, BlockParamType::Modulation) => Some("Modulation input; connect a cable instead"),
        (_, _, BlockParamType::Sample { .. }) => Some("Loads a sample asset"),
        (_, _, BlockParamType::Choice { .. }) => Some("Selects a discrete voice algorithm or mode"),
        (BlockKind::Osc, "unison" | "spread", _) => {
            Some("Rebuilds the oscillator's unison phase bank")
        }
        (BlockKind::Reverb, "size", _) => Some("Changes the lengths of the room delay lines"),
        (_, _, BlockParamType::Float { .. } | BlockParamType::Integer { .. }) => None,
    }
}

fn block_target(block: &Block, name: &str) -> Option<AutomationTarget> {
    if block.kind() == BlockKind::Filter && name == "cutoff" {
        return filter_cutoff_target(Some(block.value(name)?.as_f64()?));
    }
    block_automation_limit(block.kind(), name)
        .is_none()
        .then_some(())?;
    numeric_target(block.kind(), name, block.value(name)?.as_f64()?)
}

fn numeric_target(kind: BlockKind, name: &str, base: f64) -> Option<AutomationTarget> {
    let param = kind.spec().params.iter().find(|param| param.name == name)?;
    let (min, max, stepped) = match param.ty {
        BlockParamType::Float { min, max, .. } => (min, max, false),
        BlockParamType::Integer { min, max, .. } => (f64::from(min), f64::from(max), true),
        _ => return None,
    };
    Some(AutomationTarget {
        stepped,
        ..linear_target(base, &(min..=max), param.unit)
    })
}

fn block_targets(block: &Block) -> impl Iterator<Item = (String, AutomationTarget)> + '_ {
    block.kind().spec().params.iter().filter_map(move |param| {
        Some((
            format!("{}.{}", block.id(), param.name),
            block_target(block, param.name)?,
        ))
    })
}

/// Interpolation between automation breakpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationScale {
    /// Equal differences over equal times.
    Linear,
    /// Equal ratios over equal times.
    Exponential,
    /// Zero before the first point; each point takes effect immediately.
    Step,
}

/// A control resolved against the track's current sound and mixer settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct AutomationTarget {
    /// Display unit.
    pub unit: &'static str,
    /// Inclusive lower bound.
    pub min: f64,
    /// Inclusive upper bound.
    pub max: f64,
    /// Interpolation between points.
    pub scale: AutomationScale,
    /// Effective control value without automation.
    pub base: f64,
    /// Breakpoints use integer values.
    pub stepped: bool,
}

impl AutomationTarget {
    fn contains(self, value: f64) -> bool {
        (self.min..=self.max).contains(&value)
    }

    fn range_description(self) -> String {
        let unit = if self.unit.is_empty() { "" } else { " " };
        format!("takes {} to {}{unit}{}", self.min, self.max, self.unit)
    }

    pub(super) fn point_value(self, target: &str, value: f64) -> Result<f64, CommandError> {
        let stored = if self.stepped { value.round() } else { value };
        if self.contains(value) && self.contains(stored) {
            Ok(stored)
        } else {
            Err(CommandError::new(
                "invalid_value",
                format!("{target} automation {}", self.range_description()),
                "Pass a value in that range.",
            ))
        }
    }
}

fn level_target(base: f64) -> AutomationTarget {
    linear_target(base, &VOLUME, "dB")
}

fn linear_target(
    base: f64,
    range: &std::ops::RangeInclusive<f64>,
    unit: &'static str,
) -> AutomationTarget {
    AutomationTarget {
        unit,
        min: *range.start(),
        max: *range.end(),
        scale: AutomationScale::Linear,
        base,
        stepped: false,
    }
}

const HOLD: AutomationTarget = AutomationTarget {
    unit: "",
    min: 0.0,
    max: 1.0,
    scale: AutomationScale::Step,
    base: 0.0,
    stepped: true,
};

fn filter_cutoff_target(base: Option<f64>) -> Option<AutomationTarget> {
    let param = BlockKind::Filter
        .spec()
        .params
        .iter()
        .find(|param| param.name == "cutoff")?;
    let BlockParamType::Float { default, min, max } = param.ty else {
        return None;
    };
    Some(AutomationTarget {
        unit: param.unit,
        min,
        max,
        scale: AutomationScale::Exponential,
        base: base.unwrap_or(default),
        stepped: false,
    })
}

/// An automatable control on a built-in EQ band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqControl {
    /// Centre, midpoint or corner frequency in Hz.
    Frequency,
    /// Boost or cut in dB, unavailable on pass filters.
    Gain,
    /// Quality factor, available only on peak filters.
    Q,
}

impl EqControl {
    fn name(self) -> &'static str {
        match self {
            Self::Frequency => "frequency",
            Self::Gain => "gain",
            Self::Q => "q",
        }
    }

    fn resolve(self, band: EqBand) -> Option<AutomationTarget> {
        let base = match self {
            Self::Frequency => band.frequency_hz,
            Self::Gain if !band.kind.shape().is_pass() => band.gain_db,
            Self::Gain => return None,
            Self::Q => match band.kind {
                EqBandKind::Peak { q } => q,
                _ => return None,
            },
        };
        Some(self.target(Some(base)))
    }

    fn target(self, base: Option<f64>) -> AutomationTarget {
        let (unit, range, scale, default) = match self {
            Self::Frequency => ("Hz", EQ_FREQUENCY_HZ, AutomationScale::Exponential, 20.0),
            Self::Gain => ("dB", EQ_GAIN_DB, AutomationScale::Linear, 0.0),
            Self::Q => ("", EQ_Q, AutomationScale::Linear, 1.0),
        };
        AutomationTarget {
            unit,
            min: *range.start(),
            max: *range.end(),
            scale,
            base: base.unwrap_or(default),
            stepped: false,
        }
    }
}

fn compressor_target(settings: CompressorSettings, name: &str) -> Option<AutomationTarget> {
    let base = match name {
        "threshold" => settings.threshold_db,
        "ratio" => settings.ratio,
        "attack" => settings.attack_ms,
        "release" => settings.release_ms,
        "makeup" => settings.makeup_db,
        _ => return None,
    };
    numeric_target(BlockKind::Compressor, name, base)
}

/// Splits an EQ automation target into its insert ID, zero-based band and control.
pub fn split_eq_target(target: &str) -> Option<(&str, usize, EqControl)> {
    let (insert, suffix) = target.split_once(".band")?;
    id_number(insert, 'i')?;
    let (band, control) = suffix.split_once('.')?;
    if !band.bytes().all(|byte| byte.is_ascii_digit()) || band.starts_with('0') {
        return None;
    }
    let band = band.parse::<u8>().ok()?;
    if !(1..=EQ_BAND_COUNT).contains(&band) {
        return None;
    }
    let control = match control {
        "frequency" => EqControl::Frequency,
        "gain" => EqControl::Gain,
        "q" => EqControl::Q,
        _ => return None,
    };
    Some((insert, usize::from(band - 1), control))
}

/// A mixer strip that owns its controls and automation lanes.
#[derive(Clone, Copy, Debug)]
pub enum ControlOwner<'a> {
    /// An instrument or audio track.
    Track(&'a Track),
    /// A shared effect return.
    Return(&'a Return),
    /// The master strip.
    Master(&'a Master),
}

impl<'a> ControlOwner<'a> {
    /// Stable command-facing ID.
    pub fn id(self) -> &'a str {
        match self {
            Self::Track(track) => track.id(),
            Self::Return(ret) => ret.id(),
            Self::Master(_) => "master",
        }
    }

    /// Mixer strip kind.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Track(_) => "track",
            Self::Return(_) => "return",
            Self::Master(_) => "master",
        }
    }

    /// Display name.
    pub fn name(self) -> &'a str {
        match self {
            Self::Track(track) => track.name(),
            Self::Return(ret) => ret.name(),
            Self::Master(_) => "Master",
        }
    }

    /// All stored lanes, including disabled and unresolved lanes.
    pub fn lanes(self) -> &'a [Lane] {
        match self {
            Self::Track(track) => track.automation(),
            Self::Return(ret) => ret.automation(),
            Self::Master(master) => master.automation(),
        }
    }

    /// Resolves an automatable mixer strip control.
    pub fn mixer_target(self, target: &str) -> Option<AutomationTarget> {
        match (self, target) {
            (Self::Track(track), "volume") => Some(level_target(track.volume_db())),
            (Self::Return(ret), "volume") => Some(level_target(ret.volume_db())),
            (Self::Master(master), "volume") => Some(level_target(master.volume_db)),
            (Self::Track(track), "pan") => Some(linear_target(track.pan(), &PAN, "")),
            (Self::Return(ret), "pan") => Some(linear_target(ret.pan(), &PAN, "")),
            (Self::Master(master), "limiter.gain") => {
                Some(linear_target(master.limiter_gain_db, &LIMITER_GAIN, "dB"))
            }
            _ => None,
        }
    }

    /// Lists the automatable controls on a return or master mixer strip.
    pub fn mixer_targets(self) -> impl Iterator<Item = (String, AutomationTarget)> + 'a {
        ["volume", "pan", "limiter.gain"]
            .into_iter()
            .filter_map(move |id| Some((id.to_owned(), self.mixer_target(id)?)))
    }

    fn bus_blocks(self) -> impl Iterator<Item = &'a Block> {
        match self {
            Self::Track(_) => &[],
            Self::Return(ret) => ret.effects(),
            Self::Master(master) => master.effects(),
        }
        .iter()
        .filter_map(super::ReturnEffect::block)
    }

    /// Lists automatable mixer and native effect controls for a bus.
    pub fn bus_targets(self) -> impl Iterator<Item = (String, AutomationTarget)> + 'a {
        self.mixer_targets()
            .chain(self.bus_blocks().flat_map(block_targets))
    }

    /// A CLAP assignment on this owner. No effect ID means the track instrument.
    pub fn clap(self, effect: Option<&str>) -> Option<&'a ClapSound> {
        match self {
            Self::Track(track) => match effect {
                Some(id) => track.clap_insert(id),
                None => track.clap_sound(),
            },
            Self::Return(ret) => ret.effects.clap_target(effect?),
            Self::Master(master) => master.effects.clap_target(effect?),
        }
    }
}

impl Project {
    /// Finds a track, return or master by its command-facing ID.
    ///
    /// # Errors
    /// Returns an error for an unknown strip.
    pub fn control_owner(&self, id: &str) -> Result<ControlOwner<'_>, CommandError> {
        match id.as_bytes().first() {
            _ if id == "master" => Ok(ControlOwner::Master(&self.master)),
            Some(b'r') => self.return_bus(id).map(|ret| ControlOwner::Return(ret)),
            _ => self.track(id).map(ControlOwner::Track),
        }
    }

    /// Lists control owners in mixer order.
    pub fn control_owners(&self) -> impl Iterator<Item = ControlOwner<'_>> {
        self.tracks()
            .iter()
            .map(|track| ControlOwner::Track(track))
            .chain(self.returns().iter().map(|ret| ControlOwner::Return(ret)))
            .chain([ControlOwner::Master(&self.master)])
    }

    pub(super) fn lanes_mut<'a>(&mut self, id: &'a str) -> Result<LanesMut<'_, 'a>, CommandError> {
        let automation = match id.as_bytes().first() {
            _ if id == "master" => &mut self.master.automation,
            Some(b'r') => &mut self.return_mut(id)?.automation,
            _ => &mut self.track_mut(id)?.automation,
        };
        Ok(LanesMut { id, automation })
    }

    /// The assigned patch or effect-chain blocks for a mixer strip.
    pub fn control_blocks<'a>(
        &'a self,
        owner: ControlOwner<'a>,
    ) -> impl Iterator<Item = &'a Block> {
        let patch = match owner {
            ControlOwner::Track(track) => self.automation_patch(track),
            _ => None,
        };
        patch
            .into_iter()
            .flat_map(Patch::blocks)
            .chain(owner.bus_blocks())
    }

    /// Resolves a target on any mixer strip.
    pub fn resolve_control(
        &self,
        owner: ControlOwner<'_>,
        target: &str,
    ) -> Option<AutomationTarget> {
        if split_param_target(target).is_some() {
            let param = owner
                .lanes()
                .iter()
                .find(|lane| lane.target() == target)?
                .param()?;
            return param.resolve(owner, target);
        }
        match owner {
            ControlOwner::Track(track) => self.resolve_automation_target(track, target),
            ControlOwner::Return(_) | ControlOwner::Master(_) => {
                owner.mixer_target(target).or_else(|| {
                    let (id, name) = target.split_once('.')?;
                    let block = owner.bus_blocks().find(|block| block.id() == id)?;
                    block_target(block, name)
                })
            }
        }
    }

    /// Resolves a target against a track's current patch or mixer settings.
    pub fn resolve_automation_target(
        &self,
        track: &Track,
        target: &str,
    ) -> Option<AutomationTarget> {
        if let Some(target) = ControlOwner::Track(track).mixer_target(target) {
            return Some(target);
        }
        if target == "hold" {
            return self.automation_patch(track).map(|_| HOLD);
        }
        if let Some(id) = target.strip_prefix("send.")
            && self.return_bus(id).is_ok()
        {
            let base = track
                .sends()
                .iter()
                .find(|send| send.return_id() == id)
                .map_or(*VOLUME.start(), super::Send::level_db);
            return Some(level_target(base));
        }
        if split_param_target(target).is_some() {
            let param = track
                .automation()
                .iter()
                .find(|lane| lane.target() == target)?
                .param()?;
            return param.resolve(ControlOwner::Track(track), target);
        }
        if let Some((id, band, control)) = split_eq_target(target) {
            let insert = track.inserts().iter().find(|insert| insert.id() == id)?;
            let InsertEffect::Eq { bands } = insert.effect() else {
                return None;
            };
            return control.resolve(bands[band]);
        }
        let (id, name) = target.split_once('.')?;
        if let Some(insert) = track.inserts().iter().find(|insert| insert.id() == id)
            && let InsertEffect::Compressor { settings, .. } = insert.effect()
        {
            return compressor_target(*settings, name);
        }
        let block = self
            .automation_patch(track)?
            .blocks()
            .iter()
            .find(|block| block.id() == id)?;
        block_target(block, name)
    }

    /// Lists volume, patch controls, sends, EQ controls in insert and band order, and resolved parameter lanes.
    pub fn automation_targets<'a>(
        &'a self,
        track: &'a Track,
    ) -> impl Iterator<Item = (String, AutomationTarget)> + 'a {
        let blocks = || {
            self.automation_patch(track)
                .into_iter()
                .flat_map(|patch| patch.blocks().iter().flat_map(block_targets))
        };
        let cutoff = |(id, _): &(String, AutomationTarget)| id.ends_with(".cutoff");
        let compressors = track.inserts().iter().flat_map(|insert| {
            BlockKind::Compressor
                .spec()
                .params
                .iter()
                .filter_map(move |param| {
                    let InsertEffect::Compressor { settings, .. } = insert.effect() else {
                        return None;
                    };
                    Some((
                        format!("{}.{}", insert.id(), param.name),
                        compressor_target(*settings, param.name)?,
                    ))
                })
        });
        let eq_bands = track.inserts().iter().flat_map(|insert| {
            let bands = match insert.effect() {
                InsertEffect::Eq { bands } => bands.as_slice(),
                _ => &[],
            };
            bands.iter().enumerate().flat_map(move |(index, &band)| {
                [EqControl::Frequency, EqControl::Gain, EqControl::Q]
                    .into_iter()
                    .filter_map(move |control| {
                        let target = control.resolve(band)?;
                        let name = format!("{}.band{}.{}", insert.id(), index + 1, control.name());
                        Some((name, target))
                    })
            })
        });
        std::iter::once((String::from("volume"), level_target(track.volume_db())))
            .chain(blocks().filter(cutoff))
            .chain(self.returns().iter().filter_map(|ret| {
                let id = format!("send.{}", ret.id());
                let control = self.resolve_automation_target(track, &id)?;
                Some((id, control))
            }))
            .chain(eq_bands)
            .chain(compressors)
            .chain(blocks().filter(move |row| !cutoff(row)))
            .chain(
                ControlOwner::Track(track)
                    .mixer_targets()
                    .filter(|(id, _)| id != "volume"),
            )
            .chain(
                self.resolve_automation_target(track, "hold")
                    .map(|control| (String::from("hold"), control)),
            )
            .chain(track.automation().iter().filter_map(|lane| {
                Some((
                    lane.target.clone(),
                    lane.param()?
                        .resolve(ControlOwner::Track(track), lane.target())?,
                ))
            }))
    }

    fn automation_patch(&self, track: &Track) -> Option<&Patch> {
        if track.kind() != TrackKind::Notes {
            return None;
        }
        match self.track_sound(track)?.payload {
            CatalogPayload::Patch(patch) => Some(patch),
            CatalogPayload::Kit(_) => None,
        }
    }

    pub(super) fn require_automation_target(
        &self,
        track: &str,
        target: &str,
        new_param: Option<&AutomationParam>,
    ) -> Result<AutomationTarget, CommandError> {
        let owner = self.control_owner(track)?;
        if let Some(resolved) = self.resolve_control(owner, target) {
            return Ok(resolved);
        }
        if canonical_param(target) && owner.lanes().iter().any(|lane| lane.target() == target) {
            return Err(CommandError::new(
                "stale_param_lane",
                format!("The automation lane {target} on {track} belongs to a different plugin."),
                format!(
                    "Run fast-forward automation clear {track} {target} to clear the stale lane first."
                ),
            ));
        }
        new_param
            .filter(|param| param.valid() && canonical_param(target))
            .and_then(|param| param.resolve(owner, target))
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_target",
                    format!("unknown automation target {target:?} on {track}"),
                    format!(
                        "Use fast-forward automation targets {track} to see available controls."
                    ),
                )
            })
    }
}

/// Splits a CLAP automation target into its optional insert ID and parameter selector.
pub fn split_param_target(target: &str) -> Option<(Option<&str>, &str)> {
    if let Some(selector) = target.strip_prefix("param:") {
        return Some((None, selector));
    }
    let (insert, selector) = target.split_once(".param:")?;
    id_number(insert, 'i')?;
    Some((Some(insert), selector))
}

fn canonical_param(target: &str) -> bool {
    split_param_target(target)
        .is_some_and(|(_, key)| key.parse::<u32>().is_ok_and(|id| key == id.to_string()))
}

/// A snapshot of a CLAP parameter's metadata when its lane was created.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationParam {
    /// CLAP instrument or effect descriptor ID.
    pub plugin: String,
    /// Parameter display name.
    pub name: String,
    /// Slash-separated module path, empty at the root.
    pub module: String,
    /// Inclusive lower bound in plain units.
    pub min: f64,
    /// Inclusive upper bound in plain units.
    pub max: f64,
    /// Default plain value, not the plugin's current value.
    pub default: f64,
    /// Whether breakpoints use integer values.
    pub stepped: bool,
}

impl AutomationParam {
    fn valid(&self) -> bool {
        !self.plugin.trim().is_empty()
            && self.min.is_finite()
            && self.max.is_finite()
            && self.control().contains(self.default)
    }

    fn resolve(&self, owner: ControlOwner<'_>, target: &str) -> Option<AutomationTarget> {
        let (insert, _) = split_param_target(target)?;
        let sound = owner.clap(insert)?;
        (sound.clap_id() == self.plugin).then(|| self.control())
    }

    fn control(&self) -> AutomationTarget {
        AutomationTarget {
            unit: "",
            min: self.min,
            max: self.max,
            scale: AutomationScale::Linear,
            base: self.default,
            stepped: self.stepped,
        }
    }
}

/// The value of a track control over song time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    target: String,
    enabled: bool,
    points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    param: Option<AutomationParam>,
}

/// A breakpoint at a song beat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    #[serde(deserialize_with = "point_beat")]
    beat: Ticks,
    #[serde(deserialize_with = "point_value")]
    value: f64,
}

fn point_beat<'de, D: Deserializer<'de>>(input: D) -> Result<Ticks, D::Error> {
    let beat = f64::deserialize(input)?;
    // Keep negative beats invalid even when rounding would turn them into zero.
    // The lane validator can then name the track and target in the error.
    if beat < 0.0 {
        Ok(Ticks::ZERO.minus(Ticks::ONE))
    } else {
        Ticks::try_from(beat).map_err(de::Error::custom)
    }
}

fn point_value<'de, D: Deserializer<'de>>(input: D) -> Result<f64, D::Error> {
    // Keep null (how JSON serializes nonfinite floats) and overflowing numbers
    // for lane validation, where the track and target are known.
    let raw = Box::<RawValue>::deserialize(input)?;
    if raw.get() == "null" {
        Ok(f64::NAN)
    } else {
        raw.get().parse().map_err(de::Error::custom)
    }
}

impl Lane {
    /// Returns the name of the automated control.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Returns stored CLAP metadata, even if the lane no longer resolves.
    pub fn param(&self) -> Option<&AutomationParam> {
        self.param.as_ref()
    }

    /// Returns whether this lane is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Returns breakpoints in ascending song beat order.
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// Evaluates the lane, holding its end values outside the breakpoints except
    /// before the first step, where the value is zero.
    ///
    /// # Panics
    /// A lane deserialized outside project loading can be invalid and have no points.
    pub fn value_at(&self, beat: f64, scale: AutomationScale) -> f64 {
        let next = self
            .points
            .partition_point(|point| point.beat.beats() <= beat);
        if scale == AutomationScale::Step {
            return next.checked_sub(1).map_or(0.0, |i| self.points[i].value);
        }
        let left = self.points[next.saturating_sub(1)];
        match self.points.get(next) {
            Some(right) if next > 0 && beat > left.beat.beats() => {
                let start = left.beat.beats();
                let fraction = (beat - start) / (right.beat.beats() - start);
                match scale {
                    AutomationScale::Linear => {
                        (1.0 - fraction) * left.value + fraction * right.value
                    }
                    AutomationScale::Exponential => {
                        left.value * (right.value / left.value).powf(fraction)
                    }
                    AutomationScale::Step => unreachable!("steps were evaluated above"),
                }
            }
            _ => left.value,
        }
    }
}

impl Point {
    /// Returns the breakpoint's song time.
    pub fn beat(&self) -> Ticks {
        self.beat
    }

    /// Returns the control value at the breakpoint.
    pub fn value(&self) -> f64 {
        self.value
    }
}

pub(super) struct LanesMut<'a, 'id> {
    id: &'id str,
    automation: &'a mut Vec<Lane>,
}

impl LanesMut<'_, '_> {
    pub(super) fn set_point(
        &mut self,
        target: String,
        beat: Ticks,
        value: f64,
        param: Option<AutomationParam>,
    ) -> &Lane {
        let point = Point { beat, value };
        if let Some(index) = self.find_lane(&target) {
            let lane = &mut self.automation[index];
            match lane.points.binary_search_by_key(&beat, Point::beat) {
                Ok(i) => lane.points[i] = point,
                Err(i) => lane.points.insert(i, point),
            }
            lane
        } else {
            let index = self.automation.len();
            self.automation.push(Lane {
                target,
                enabled: true,
                points: vec![point],
                param,
            });
            &self.automation[index]
        }
    }

    pub(super) fn remove_point(
        &mut self,
        target: &str,
        beat: Ticks,
    ) -> Result<Option<&Lane>, CommandError> {
        let index = self.lane_index(target)?;
        let points = &mut self.automation[index].points;
        let point = points
            .binary_search_by_key(&beat, Point::beat)
            .map_err(|_insertion_index| no_point_at(self.id, target, beat))?;
        points.remove(point);
        Ok(self.remaining_lane(index))
    }

    pub(super) fn clear_points(
        &mut self,
        target: &str,
        from: Option<Ticks>,
        to: Option<Ticks>,
    ) -> Result<Option<&Lane>, CommandError> {
        let index = self.lane_index(target)?;
        let points = &mut self.automation[index].points;
        let start = from.map_or(0, |beat| points.partition_point(|point| point.beat < beat));
        let end = to.map_or(points.len(), |beat| {
            points.partition_point(|point| point.beat < beat)
        });
        if start >= end {
            return Err(no_point(format!(
                "{} {target} has no point in that range",
                self.id
            )));
        }
        points.drain(start..end);
        Ok(self.remaining_lane(index))
    }

    pub(super) fn move_point(
        &mut self,
        target: &str,
        beat: Ticks,
        to: Option<Ticks>,
        value: Option<f64>,
        resolved: AutomationTarget,
    ) -> Result<&Lane, CommandError> {
        let value = value
            .map(|value| resolved.point_value(target, value))
            .transpose()?;
        let index = self
            .find_lane(target)
            .ok_or_else(|| no_point_at(self.id, target, beat))?;
        let lane = &mut self.automation[index];
        let points = &mut lane.points;
        let source = points
            .binary_search_by_key(&beat, Point::beat)
            .map_err(|_insertion_index| no_point_at(self.id, target, beat))?;
        let value = if let Some(value) = value {
            value
        } else {
            resolved.point_value(target, points[source].value)?
        };
        if let Some(to) = to.filter(|&to| to != beat) {
            let Err(destination) = points.binary_search_by_key(&to, Point::beat) else {
                return Err(CommandError::new(
                    "point_exists",
                    format!(
                        "{} {target} already has a point at beat {}",
                        self.id,
                        to.beats()
                    ),
                    "Choose a beat without a breakpoint, or use fast-forward automation set to edit that point.",
                ));
            };
            points.remove(source);
            let destination = destination - usize::from(source < destination);
            points.insert(destination, Point { beat: to, value });
        } else {
            points[source].value = value;
        }
        Ok(lane)
    }

    pub(super) fn enable_lane(
        &mut self,
        target: &str,
        on: Option<bool>,
    ) -> Result<&Lane, CommandError> {
        let index = self.lane_index(target)?;
        let lane = &mut self.automation[index];
        lane.enabled = on.unwrap_or(!lane.enabled);
        Ok(lane)
    }

    fn find_lane(&self, target: &str) -> Option<usize> {
        self.automation
            .iter()
            .position(|lane| lane.target == target)
    }

    fn lane_index(&self, target: &str) -> Result<usize, CommandError> {
        self.find_lane(target).ok_or_else(|| {
            CommandError::new(
                "no_lane",
                format!("{} has no {target} automation", self.id),
                "Use fast-forward automation set to add a breakpoint.",
            )
        })
    }

    fn remaining_lane(&mut self, index: usize) -> Option<&Lane> {
        if self.automation[index].points.is_empty() {
            self.automation.remove(index);
            None
        } else {
            Some(&self.automation[index])
        }
    }
}

impl Project {
    pub(super) fn validate_automation(&self, owner: ControlOwner<'_>) -> Result<(), FileError> {
        let mut targets = BTreeSet::new();
        for lane in owner.lanes() {
            let invalid = |reason: &str| {
                FileError::Automation(format!(
                    "{} {} automation {reason}",
                    owner.id(),
                    lane.target
                ))
            };
            let control = if split_param_target(&lane.target).is_some() {
                if !canonical_param(&lane.target) {
                    return Err(invalid("must use a decimal parameter ID"));
                }
                let param = lane
                    .param()
                    .ok_or_else(|| invalid("has no parameter descriptor"))?;
                if !param.valid() {
                    return Err(invalid("has an invalid parameter descriptor"));
                }
                Some(param.control())
            } else {
                if lane.param().is_some() {
                    return Err(invalid("has an unexpected parameter descriptor"));
                }
                self.resolve_control(owner, lane.target())
                    .or_else(|| (lane.target() == "hold").then_some(HOLD))
                    .or_else(|| {
                        split_eq_target(lane.target()).map(|(_, _, control)| control.target(None))
                    })
                    .or_else(|| {
                        // A missing filter does not change the units of a saved cutoff lane.
                        Block::check_id(lane.target().strip_suffix(".cutoff")?).ok()?;
                        filter_cutoff_target(None)
                    })
            };
            if !targets.insert(&lane.target) {
                return Err(invalid("has duplicate lanes"));
            }
            if lane.points.is_empty() {
                return Err(invalid("has no points"));
            }
            let mut previous = None;
            for point in &lane.points {
                if point.beat < Ticks::ZERO {
                    return Err(invalid("has a negative beat"));
                }
                if previous.is_some_and(|beat| point.beat <= beat) {
                    return Err(invalid("beats are not strictly rising"));
                }
                previous = Some(point.beat);
                if !point.value.is_finite() {
                    return Err(invalid("has a nonfinite value"));
                }
                if let Some(target) = control {
                    if !target.contains(point.value) {
                        return Err(invalid(&target.range_description()));
                    }
                    if target.scale == AutomationScale::Step && point.value.fract() != 0.0 {
                        return Err(invalid("must use 0 or 1"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn no_point_at(track: &str, target: &str, beat: Ticks) -> CommandError {
    no_point(format!(
        "{track} {target} has no point at beat {}",
        beat.beats()
    ))
}

fn no_point(message: String) -> CommandError {
    CommandError::new(
        "no_point",
        message,
        "Use fast-forward automation list to see the breakpoints.",
    )
}
