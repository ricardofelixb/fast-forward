//! Editing and paint for a track envelope in song time.

use std::sync::Arc;

use egui::{
    Color32, FontId, Painter, PointerButton, Pos2, Rect, Response, Shape, StrokeKind, pos2, vec2,
};
use ff_core::{
    AutomationScale, AutomationTarget, Command, Lane as AutomationLane, Point, Project, Ticks,
    Track, ValueError,
};

use super::{
    Timeline,
    input::{AfterCommand, PointAction, TimelineAction, seek},
    row,
    view::{Hit, View},
};
use crate::{Palette, keys::AutomationEdit};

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

enum EnvelopeHit {
    Point(Ticks),
    Line,
    Empty,
}

struct Envelope {
    ends: [Pos2; 2],
    points: Vec<(Ticks, Pos2)>,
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
                    let beat = point.beat();
                    (
                        beat,
                        pos2(row.left() + view.x_of(beat.beats()), axis.y(point.value())),
                    )
                })
                .collect(),
        }
    }

    fn line(&self) -> impl Iterator<Item = Pos2> {
        let [left, right] = self.ends;
        std::iter::once(left)
            .chain(
                self.points
                    .iter()
                    .map(|&(_, point)| point)
                    .filter(move |point| point.x > left.x && point.x < right.x),
            )
            .chain(std::iter::once(right))
    }

    fn hit(&self, pointer: Pos2) -> EnvelopeHit {
        const SLOP: f32 = 4.0;
        if let Some(&(beat, _)) = self
            .points
            .iter()
            .filter(|(_, center)| {
                (pointer.x - center.x).abs() <= SLOP && (pointer.y - center.y).abs() <= SLOP
            })
            .min_by(|(_, a), (_, b)| a.distance_sq(pointer).total_cmp(&b.distance_sq(pointer)))
        {
            return EnvelopeHit::Point(beat);
        }
        for (left, right) in self.line().zip(self.line().skip(1)) {
            if left.x < right.x && (left.x..=right.x).contains(&pointer.x) {
                let fraction = (pointer.x - left.x) / (right.x - left.x);
                let y = egui::lerp(left.y..=right.y, fraction);
                if (pointer.y - y).abs() <= SLOP {
                    return EnvelopeHit::Line;
                }
            }
        }
        EnvelopeHit::Empty
    }

    fn draw(self, painter: &Painter, color: Color32, cursor: Option<Ticks>, foreground: Color32) {
        // Keep a solid core even when the envelope falls between pixel rows.
        painter.add(Shape::line(self.line().collect(), (2.0, color)));
        for (beat, point) in self.points {
            let rect = Rect::from_center_size(point, vec2(5.0, 5.0));
            painter.rect_filled(rect, 0, color);
            if cursor == Some(beat) {
                painter.rect_stroke(rect, 0, (1.0, foreground), StrokeKind::Outside);
            }
        }
    }
}

pub(super) struct ShownEnvelope<'a> {
    name: &'a str,
    target: Option<AutomationTarget>,
    lane: Option<&'a AutomationLane>,
}

impl Timeline {
    pub(super) fn envelope<'a>(&'a self, project: &Project, track: &'a Track) -> ShownEnvelope<'a> {
        let name = self.shown_target(track);
        ShownEnvelope {
            name,
            target: project.resolve_automation_target(track, name),
            lane: track.automation().iter().find(|lane| lane.target() == name),
        }
    }

    pub(super) fn automation_pointer(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
        project: &Project,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let primary = response.clicked_by(PointerButton::Primary);
        if !primary && !response.secondary_clicked() {
            return Ok(None);
        }
        let Some(pointer) = response.interact_pointer_pos() else {
            return Ok(None);
        };
        let pane = response.rect;
        let (index, beat) = match self.view.hit_test(pane, row_height, tracks, pointer) {
            Some(Hit::Ruler { bar }) if primary => {
                return Ok(Some(TimelineAction::run(seek(bar)?)));
            }
            Some(Hit::Lane { index, beat, .. }) => (index, beat),
            _ => return Ok(None),
        };
        let track = &tracks[index];
        let envelope = self.envelope(project, track);
        let Some(target) = envelope.target else {
            return Ok(None);
        };
        let lane = row(pane, row_height, index + 1);
        let hit = Envelope::visible(lane, self.view, target, envelope.lane).hit(pointer);
        if !primary {
            return Ok(match hit {
                EnvelopeHit::Point(beat) => {
                    Some(envelope.edit(track.id(), beat, AutomationEdit::Remove)?)
                }
                _ => None,
            });
        }
        let alt = response.ctx.input(|input| input.modifiers.alt);
        let beat = match hit {
            EnvelopeHit::Point(beat) => beat,
            _ => Ticks::try_from(snap_beat(beat, alt))?,
        };
        let value = match hit {
            EnvelopeHit::Line => Some(envelope.value_at(beat.beats(), target)),
            EnvelopeHit::Empty if response.double_clicked_by(PointerButton::Primary) => Some(
                ValueAxis::new(lane, target)
                    .value(pointer.y)
                    .clamp(target.min, target.max),
            ),
            _ => None,
        };
        let next = value.map_or(PointAction::Stay, |value| {
            PointAction::SetAutomation(envelope.add_point(track.id(), beat, value))
        });
        self.follow_automation_cursor(beat);
        Ok(Some(TimelineAction::Point {
            track: track.id().to_owned(),
            next,
        }))
    }

    pub(super) fn jump_point(&mut self, project: &Project, track: &Track, direction: i8) {
        if let Some(beat) = self.automation_cursor
            && let Some(next) = self.envelope(project, track).neighbor(beat, direction < 0)
        {
            self.follow_automation_cursor(next);
        }
    }

    pub(super) fn automation_edit(
        &self,
        project: &Project,
        track: &Track,
        edit: AutomationEdit,
    ) -> Result<TimelineAction, ValueError> {
        let beat = self
            .automation_cursor
            .expect("automation edit bindings require an automation cursor");
        self.envelope(project, track).edit(track.id(), beat, edit)
    }
}

fn snap_beat(beat: f64, alt: bool) -> f64 {
    let step = if alt { 1.0 } else { Ticks::BAR.beats() };
    (beat / step).round() * step
}

impl ShownEnvelope<'_> {
    fn point(&self, beat: Ticks) -> Option<Point> {
        let points = self.lane?.points();
        let index = points.binary_search_by_key(&beat, Point::beat).ok()?;
        Some(points[index])
    }

    fn add_point(&self, track: &str, beat: Ticks, value: f64) -> Result<Command, &'static str> {
        if self.point(beat).is_some() {
            return Err("There is already a breakpoint here.");
        }
        Ok(Command::AutomationSet {
            track: track.to_owned(),
            target: self.name.to_owned(),
            beat,
            value,
        })
    }

    fn neighbor(&self, beat: Ticks, before: bool) -> Option<Ticks> {
        let points = self.lane?.points();
        let index = if before {
            points
                .partition_point(|point| point.beat() < beat)
                .checked_sub(1)?
        } else {
            points.partition_point(|point| point.beat() <= beat)
        };
        Some(points.get(index)?.beat())
    }

    fn value_at(&self, beat: f64, target: AutomationTarget) -> f64 {
        self.lane
            .map_or(target.base, |lane| lane.value_at(beat, target.scale))
    }

    fn moved_beat(&self, beat: Ticks, step: f64) -> Result<Ticks, ValueError> {
        let start = beat.beats();
        let neighbor = self.neighbor(beat, step < 0.0);
        let end = if step < 0.0 {
            let low = neighbor.map_or(0.0, |prev| prev.beats() + Ticks::ONE.beats());
            (start + step).max(low)
        } else {
            let high = neighbor.map_or(f64::INFINITY, |next| next.beats() - Ticks::ONE.beats());
            (start + step).min(high)
        };
        Ticks::try_from(end)
    }

    fn edit(
        &self,
        track: &str,
        beat: Ticks,
        edit: AutomationEdit,
    ) -> Result<TimelineAction, ValueError> {
        use AutomationEdit as E;
        let refused = |message: &str| Ok(TimelineAction::Refused(message.into()));
        let Some(control) = self.target else {
            return Ok(TimelineAction::Refused(format!(
                "{} is unresolved.",
                self.name
            )));
        };
        let point = self.point(beat).is_some();
        let track = track.to_owned();
        let target = self.name.to_owned();
        let command = match edit {
            E::Add => match self.add_point(&track, beat, self.value_at(beat.beats(), control)) {
                Ok(command) => command,
                Err(message) => return refused(message),
            },
            E::StepValue(step) => {
                let current = self.value_at(beat.beats(), control);
                if (step < 0.0 && current <= control.min) || (step > 0.0 && current >= control.max)
                {
                    return refused("The breakpoint is at the value limit.");
                }
                let value = match control.scale {
                    AutomationScale::Linear => current + step,
                    AutomationScale::Exponential => current * 2.0_f64.powf(step / 12.0),
                }
                .clamp(control.min, control.max);
                if point {
                    Command::AutomationMove {
                        track,
                        target,
                        beat,
                        to: None,
                        value: Some(value),
                    }
                } else {
                    Command::AutomationSet {
                        track,
                        target,
                        beat,
                        value,
                    }
                }
            }
            E::MovePoint(step) if point => {
                let to = self.moved_beat(beat, step)?;
                if to == beat {
                    return refused("The breakpoint cannot move farther.");
                }
                let command = Command::AutomationMove {
                    track,
                    target,
                    beat,
                    to: Some(to),
                    value: None,
                };
                return Ok(TimelineAction::Run(
                    command.into(),
                    AfterCommand::FollowBreakpoint(to),
                ));
            }
            E::Remove if point => Command::AutomationRemove {
                track,
                target,
                beat,
            },
            E::MovePoint(_) | E::Remove => return refused("There is no breakpoint here."),
            E::Clear if self.lane.is_some() => Command::AutomationClear {
                track,
                target,
                from: None,
                to: None,
            },
            E::Toggle if self.lane.is_some() => Command::AutomationEnable {
                track,
                target,
                on: None,
            },
            E::Clear | E::Toggle => return refused("There is no automation lane here."),
            E::ExactValue => {
                return Ok(TimelineAction::Prompt(
                    format!("automation set {track} {target} {}", beat.beats()),
                    None,
                ));
            }
        };
        Ok(TimelineAction::run(command))
    }

    pub(super) fn draw(
        &self,
        painter: &Painter,
        row: Rect,
        view: View,
        cursor: Option<Ticks>,
        palette: &Palette,
    ) {
        if let Some(target) = self.target {
            let color = if self.lane.is_some_and(AutomationLane::enabled) {
                palette.red
            } else {
                palette.muted
            };
            Envelope::visible(row, view, target, self.lane).draw(
                painter,
                color,
                cursor,
                palette.foreground,
            );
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
            let value = self.value_at(beat, target);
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
