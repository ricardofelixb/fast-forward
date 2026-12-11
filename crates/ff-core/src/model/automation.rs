use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;

use super::{FileError, Project, Track, TrackKind};
use crate::{
    Block, BlockKind, BlockParamType, CatalogPayload, CommandError, Patch, Ticks,
    registry::{VOLUME, id_number},
};

/// Interpolation between automation breakpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationScale {
    /// Equal differences over equal times.
    Linear,
    /// Equal ratios over equal times.
    Exponential,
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
    AutomationTarget {
        unit: "dB",
        min: *VOLUME.start(),
        max: *VOLUME.end(),
        scale: AutomationScale::Linear,
        base,
        stepped: false,
    }
}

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

impl Project {
    /// Resolves a target against a track's current patch or mixer settings.
    pub fn resolve_automation_target(
        &self,
        track: &Track,
        target: &str,
    ) -> Option<AutomationTarget> {
        if target == "volume" {
            return Some(level_target(track.volume_db()));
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
            return param.resolve(track, target);
        }
        let id = target.strip_suffix(".cutoff")?;
        let block = self
            .automation_patch(track)?
            .blocks()
            .iter()
            .find(|block| block.id() == id && block.kind() == BlockKind::Filter)?;
        filter_cutoff_target(Some(block.value("cutoff")?.as_f64()?))
    }

    /// Lists volume, patch controls in block order, sends in return order, and resolved parameter lanes.
    pub fn automation_targets<'a>(
        &'a self,
        track: &'a Track,
    ) -> impl Iterator<Item = (String, AutomationTarget)> + 'a {
        let cutoffs = self.automation_patch(track).into_iter().flat_map(|patch| {
            patch
                .blocks()
                .iter()
                .filter(|block| block.kind() == BlockKind::Filter)
                .map(|block| format!("{}.cutoff", block.id()))
        });
        std::iter::once(String::from("volume"))
            .chain(cutoffs)
            .chain(
                self.returns()
                    .iter()
                    .map(|ret| format!("send.{}", ret.id())),
            )
            .filter_map(|target| {
                self.resolve_automation_target(track, &target)
                    .map(|control| (target, control))
            })
            .chain(track.automation().iter().filter_map(|lane| {
                Some((
                    lane.target.clone(),
                    lane.param()?.resolve(track, lane.target())?,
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
        let owner = self.track(track)?;
        if let Some(resolved) = self.resolve_automation_target(owner, target) {
            return Ok(resolved);
        }
        if canonical_param(target) && owner.find_lane(target).is_some() {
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

    fn resolve(&self, track: &Track, target: &str) -> Option<AutomationTarget> {
        let (insert, _) = split_param_target(target)?;
        let sound = match insert {
            Some(id) => track.clap_insert(id),
            None => track.clap_sound(),
        }?;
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

    /// Interpolates between breakpoints and holds the end values outside them.
    ///
    /// # Panics
    /// A lane deserialized outside project loading can be invalid and have no points.
    pub fn value_at(&self, beat: f64, scale: AutomationScale) -> f64 {
        let next = self
            .points
            .partition_point(|point| point.beat.beats() <= beat);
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

impl Track {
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
            .map_err(|_insertion_index| no_point_at(&self.id, target, beat))?;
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
            .ok_or_else(|| no_point_at(&self.id, target, beat))?;
        let lane = &mut self.automation[index];
        let points = &mut lane.points;
        let source = points
            .binary_search_by_key(&beat, Point::beat)
            .map_err(|_insertion_index| no_point_at(&self.id, target, beat))?;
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
    pub(super) fn validate_automation(&self, track: &Track) -> Result<(), FileError> {
        let mut targets = BTreeSet::new();
        for lane in track.automation() {
            let invalid = |reason: &str| {
                FileError::Automation(format!(
                    "{} {} automation {reason}",
                    track.id(),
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
                self.resolve_automation_target(track, lane.target())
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
                if let Some(target) = control.filter(|target| !target.contains(point.value)) {
                    return Err(invalid(&target.range_description()));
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
