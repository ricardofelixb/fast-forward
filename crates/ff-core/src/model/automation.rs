use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;

use super::{FileError, Project, Track, TrackKind};
use crate::{
    Block, BlockKind, BlockParamType, CatalogPayload, CommandError, Patch, Ticks, registry::VOLUME,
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
}

impl AutomationTarget {
    fn contains(self, value: f64) -> bool {
        (self.min..=self.max).contains(&value)
    }

    fn range_description(self) -> String {
        format!("takes {} to {} {}", self.min, self.max, self.unit)
    }

    pub(super) fn check_value(self, target: &str, value: f64) -> Result<(), CommandError> {
        if self.contains(value) {
            Ok(())
        } else {
            Err(CommandError::new(
                "invalid_value",
                format!("{target} automation {}", self.range_description()),
                "Pass a value in that range.",
            ))
        }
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
            return Some(AutomationTarget {
                unit: "dB",
                min: *VOLUME.start(),
                max: *VOLUME.end(),
                scale: AutomationScale::Linear,
                base: track.volume_db(),
            });
        }
        let id = target.strip_suffix(".cutoff")?;
        let block = self
            .automation_patch(track)?
            .blocks()
            .iter()
            .find(|block| block.id() == id && block.kind() == BlockKind::Filter)?;
        filter_cutoff_target(Some(block.value("cutoff")?.as_f64()?))
    }

    /// Lists the track's available automation controls, in mixer then patch block order.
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
            .filter_map(|target| {
                self.resolve_automation_target(track, &target)
                    .map(|control| (target, control))
            })
    }

    fn automation_patch(&self, track: &Track) -> Option<&Patch> {
        if track.kind() != TrackKind::Notes {
            return None;
        }
        match self.find_sound(track.patch())?.payload {
            CatalogPayload::Patch(patch) => Some(patch),
            CatalogPayload::Kit(_) => None,
        }
    }

    pub(super) fn require_automation_target(
        &self,
        track: &str,
        target: &str,
    ) -> Result<AutomationTarget, CommandError> {
        self.resolve_automation_target(self.track(track)?, target)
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

/// The value of a track control over song time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    target: String,
    enabled: bool,
    points: Vec<Point>,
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
    pub(super) fn set_point(&mut self, target: String, beat: Ticks, value: f64) -> &Lane {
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
        if let Some(value) = value {
            resolved.check_value(target, value)?;
        }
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
            let value = points[source].value;
            resolved.check_value(target, value)?;
            value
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
            let control = self
                .resolve_automation_target(track, lane.target())
                .or_else(|| {
                    // A missing filter does not change the units of a saved cutoff lane.
                    Block::check_id(lane.target().strip_suffix(".cutoff")?).ok()?;
                    filter_cutoff_target(None)
                });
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
