use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;

use super::{FileError, Track};
use crate::{CommandError, Ticks, registry::VOLUME};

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
    pub fn value_at(&self, beat: f64) -> f64 {
        let next = self
            .points
            .partition_point(|point| point.beat.beats() <= beat);
        let left = self.points[next.saturating_sub(1)];
        match self.points.get(next) {
            Some(right) if next > 0 => {
                let start = left.beat.beats();
                let fraction = (beat - start) / (right.beat.beats() - start);
                (1.0 - fraction) * left.value + fraction * right.value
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
    ) -> Result<&Lane, CommandError> {
        let index = self
            .find_lane(target)
            .ok_or_else(|| no_point_at(&self.id, target, beat))?;
        let lane = &mut self.automation[index];
        let points = &mut lane.points;
        let source = points
            .binary_search_by_key(&beat, Point::beat)
            .map_err(|_insertion_index| no_point_at(&self.id, target, beat))?;
        let value = value.unwrap_or(points[source].value);
        if let Some(to) = to.filter(|&to| to != beat) {
            let Err(destination) = points.binary_search_by_key(&to, Point::beat) else {
                return Err(CommandError::new(
                    "point_exists",
                    format!(
                        "{} {target} already has a point at beat {}",
                        self.id,
                        to.beats()
                    ),
                    "Choose a beat without a breakpoint, or use ff automation set to edit that point.",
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
                "Use ff automation set to add a breakpoint.",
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

    pub(super) fn validate_automation(&self) -> Result<(), FileError> {
        let mut targets = BTreeSet::new();
        for lane in &self.automation {
            let invalid = |reason| {
                FileError::Automation(format!("{} {} automation {reason}", self.id, lane.target))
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
                if lane.target == "volume" && !VOLUME.contains(&point.value) {
                    return Err(invalid("takes -60 to 6 dB"));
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
        "Use ff automation list to see the breakpoints.",
    )
}
