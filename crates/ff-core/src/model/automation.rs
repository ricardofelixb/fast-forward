use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::value::RawValue;

use super::{FileError, Track};
use crate::{Ticks, registry::VOLUME};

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
    beat: Ticks,
    #[serde(deserialize_with = "point_value")]
    value: f64,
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
