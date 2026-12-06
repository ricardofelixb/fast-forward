//! Geometry and paint for a track envelope in song time.

use egui::{FontId, Painter, Pos2, Rect, Shape, pos2, vec2};
use ff_core::{AutomationScale, AutomationTarget, Lane as AutomationLane};

use super::view::View;
use crate::Palette;

struct ValueAxis {
    scale: AutomationScale,
    low: f64,
    high: f64,
    top: f32,
    bottom: f32,
}

impl ValueAxis {
    fn new(row: Rect, target: AutomationTarget) -> Self {
        let inset = 3.0_f32.min(row.height() / 2.0);
        Self {
            scale: target.scale,
            low: scaled(target.scale, target.min),
            high: scaled(target.scale, target.max),
            top: row.top() + inset,
            bottom: row.bottom() - inset,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "egui positions are single precision"
    )]
    fn y(&self, value: f64) -> f32 {
        let fraction = (scaled(self.scale, value) - self.low) / (self.high - self.low);
        egui::lerp(self.bottom..=self.top, fraction.clamp(0.0, 1.0) as f32)
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "inverse axis is shared with point editing in e07s09"
        )
    )]
    fn value(&self, y: f32) -> f64 {
        let span = self.bottom - self.top;
        let fraction = if span > 0.0 {
            f64::from((self.bottom - y) / span).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let value = egui::lerp(self.low..=self.high, fraction);
        match self.scale {
            AutomationScale::Linear => value,
            AutomationScale::Exponential => value.exp(),
        }
    }
}

fn scaled(scale: AutomationScale, value: f64) -> f64 {
    match scale {
        AutomationScale::Linear => value,
        AutomationScale::Exponential => value.ln(),
    }
}

struct Envelope {
    ends: [Pos2; 2],
    points: Vec<Pos2>,
}

impl Envelope {
    fn visible(
        row: Rect,
        view: View,
        target: AutomationTarget,
        lane: Option<&AutomationLane>,
    ) -> Self {
        let axis = ValueAxis::new(row, target);
        let left = view.first_beat;
        let right = view.beat_at(row.width());
        let y_at =
            |beat| axis.y(lane.map_or(target.base, |lane| lane.value_at(beat, target.scale)));
        let points = lane.map_or(&[][..], AutomationLane::points);
        let first = points.partition_point(|point| point.beat().beats() < left);
        let end = points.partition_point(|point| point.beat().beats() <= right);
        Self {
            ends: [pos2(row.left(), y_at(left)), pos2(row.right(), y_at(right))],
            points: points[first..end]
                .iter()
                .map(|point| {
                    pos2(
                        row.left() + view.x_of(point.beat().beats()),
                        axis.y(point.value()),
                    )
                })
                .collect(),
        }
    }

    fn draw(self, painter: &Painter, color: egui::Color32) {
        let [left, right] = self.ends;
        let line = std::iter::once(left)
            .chain(
                self.points
                    .iter()
                    .copied()
                    .filter(|point| point.x > left.x && point.x < right.x),
            )
            .chain(std::iter::once(right))
            .collect();
        painter.add(Shape::line(line, (1.0, color)));
        for point in self.points {
            painter.rect_filled(Rect::from_center_size(point, vec2(5.0, 5.0)), 0, color);
        }
    }
}

pub(super) struct ShownEnvelope<'a> {
    pub(super) name: &'a str,
    pub(super) target: Option<AutomationTarget>,
    pub(super) lane: Option<&'a AutomationLane>,
}

impl ShownEnvelope<'_> {
    pub(super) fn draw(&self, painter: &Painter, row: Rect, view: View, palette: &Palette) {
        if let Some(target) = self.target {
            let color = if self.lane.is_some_and(AutomationLane::enabled) {
                palette.red
            } else {
                palette.muted
            };
            Envelope::visible(row, view, target, self.lane).draw(painter, color);
        }
    }

    pub(super) fn readout(
        &self,
        painter: &Painter,
        row: Rect,
        beat: f64,
        font: &FontId,
        palette: &Palette,
    ) {
        let name = self.name;
        let label = if let Some(target) = self.target {
            let value = self
                .lane
                .map_or(target.base, |lane| lane.value_at(beat, target.scale));
            let suffix = if self.lane.is_some_and(|lane| !lane.enabled()) {
                " off"
            } else {
                ""
            };
            let precision = usize::from(target.unit == "dB");
            format!("{name} {value:.precision$} {}{suffix}", target.unit)
        } else {
            format!("{name} unresolved")
        };
        let galley = painter.layout_no_wrap(label, font.clone(), palette.foreground);
        let origin = row.left_top() + vec2(4.0, 2.0);
        let plate = Rect::from_min_size(origin, galley.size()).expand2(vec2(2.0, 1.0));
        painter.rect_filled(plate, 0, palette.background);
        painter.galley(origin, galley, palette.foreground);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_axis_maps_both_scales_in_both_directions() {
        let row = Rect::from_min_size(pos2(0.0, 10.0), vec2(100.0, 46.0));
        for (scale, min, middle, max) in [
            (AutomationScale::Linear, -60.0, -27.0, 6.0),
            (
                AutomationScale::Exponential,
                20.0,
                (20.0_f64 * 20_000.0).sqrt(),
                20_000.0,
            ),
        ] {
            let axis = ValueAxis::new(
                row,
                AutomationTarget {
                    unit: "",
                    scale,
                    min,
                    max,
                    base: middle,
                },
            );
            for (value, y) in [(min, 53.0), (middle, 33.0), (max, 13.0)] {
                assert!((axis.y(value) - y).abs() < 1e-5);
                assert!((axis.value(y) - value).abs() < 1e-8);
            }
        }
    }
}
