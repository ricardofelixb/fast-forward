//! Editing and paint for a track envelope in song time.

use std::{borrow::Cow, sync::Arc};

use egui::{
    Color32, FontId, Painter, PointerButton, Pos2, Rect, Response, Shape, StrokeKind, pos2, vec2,
};
use ff_core::{
    AutomationScale, AutomationTarget, Command, Lane as AutomationLane, Point, Project, Ticks,
    Track, ValueError, split_param_target,
};

use super::{
    Timeline,
    input::{AfterCommand, PointAction, TimelineAction, seek},
    view::{Hit, Rows, View},
};
use crate::{Palette, keys::AutomationEdit, param_catalog, plugin_catalog::Plugin};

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
        let span = self.high - self.low;
        let fraction = if span > 0.0 {
            (scaled(self.scale, value) - self.low) / span
        } else {
            0.5
        };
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
            AutomationScale::Linear | AutomationScale::Step => value,
            AutomationScale::Exponential => value.exp(),
        }
    }
}

fn scaled(scale: AutomationScale, value: f64) -> f64 {
    match scale {
        AutomationScale::Linear | AutomationScale::Step => value,
        AutomationScale::Exponential => value.ln(),
    }
}

enum EnvelopeHit {
    Point(Ticks),
    Line,
    Empty,
}

struct Envelope {
    stepped: bool,
    ends: [Pos2; 2],
    points: Vec<(Ticks, Pos2)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PointPreview {
    from: Ticks,
    beat: Ticks,
    value: f64,
}

#[derive(Debug)]
pub(super) struct BreakpointDrag {
    track: String,
    target: String,
    original: Option<Point>,
    origin: Pos2,
    preview: PointPreview,
}

#[derive(Clone, Copy)]
pub(super) struct EnvelopePaint<'a> {
    pub(super) cursor: Option<Ticks>,
    pub(super) hover: Option<Pos2>,
    pub(super) preview: Option<PointPreview>,
    pub(super) font: &'a FontId,
    pub(super) palette: &'a Palette,
    pub(super) effects: &'a [Plugin],
}

impl Envelope {
    fn visible(
        row: Rect,
        view: View,
        target: AutomationTarget,
        lane: Option<&AutomationLane>,
        preview: Option<PointPreview>,
    ) -> Self {
        let axis = ValueAxis::new(row, target);
        let stepped = target.scale == AutomationScale::Step;
        if lane.is_none()
            && let Some(point) = preview
        {
            let y = axis.y(point.value);
            let start = pos2(row.left() + view.x_of(point.beat.beats()), y);
            let edge = |x, before| {
                pos2(
                    x,
                    if stepped && before {
                        axis.y(target.base)
                    } else {
                        y
                    },
                )
            };
            return Self {
                stepped,
                ends: [
                    edge(row.left(), row.left() <= start.x),
                    edge(row.right(), row.right() < start.x),
                ],
                points: vec![(point.beat, start)],
            };
        }
        let points = lane.map_or(&[][..], AutomationLane::points);
        // A preview stays between its neighbors, so it can stand in for the original
        // point without copying or sorting the lane, including at the viewport edges.
        let replacement = |point: &Point| preview.filter(|preview| preview.from == point.beat());
        let beat = |point: &Point| replacement(point).map_or_else(|| point.beat(), |p| p.beat);
        let position = |point: &Point| {
            let beat = beat(point);
            let value = replacement(point).map_or_else(|| point.value(), |p| p.value);
            (
                beat,
                pos2(row.left() + view.x_of(beat.beats()), axis.y(value)),
            )
        };
        let first = points.partition_point(|point| beat(point).beats() < view.first_beat);
        let last_beat = view.beat_at(row.width());
        let end = points.partition_point(|point| beat(point).beats() <= last_beat);
        let edge = |x, split: usize| {
            let before = split.checked_sub(1).map(|index| position(&points[index]).1);
            let after = points.get(split).map(|point| position(point).1);
            let y = if stepped {
                before.map_or_else(|| axis.y(target.base), |point| point.y)
            } else {
                match (before, after) {
                    (Some(left), Some(right)) => line_y(left, right, x),
                    (Some(point), None) | (None, Some(point)) => point.y,
                    (None, None) => axis.y(target.base),
                }
            };
            pos2(x, y)
        };
        Self {
            stepped,
            ends: [edge(row.left(), first), edge(row.right(), end)],
            points: points[first..end].iter().map(position).collect(),
        }
    }

    fn line(&self) -> impl Iterator<Item = Pos2> {
        let [left, right] = self.ends;
        let points = self
            .points
            .iter()
            .map(|&(_, point)| point)
            .filter(move |point| {
                if self.stepped {
                    (left.x..=right.x).contains(&point.x)
                } else {
                    point.x > left.x && point.x < right.x
                }
            });
        std::iter::once(left)
            .chain(
                points
                    .scan(left.y, |previous, point| {
                        let corner = self.stepped.then(|| pos2(point.x, *previous));
                        *previous = point.y;
                        Some(corner.into_iter().chain(std::iter::once(point)))
                    })
                    .flatten(),
            )
            .chain(std::iter::once(right))
    }

    fn point_at(&self, pointer: Pos2) -> Option<Ticks> {
        self.points
            .iter()
            .filter(|(_, center)| {
                (pointer.x - center.x).abs() <= HIT_SLOP && (pointer.y - center.y).abs() <= HIT_SLOP
            })
            .min_by(|(_, a), (_, b)| a.distance_sq(pointer).total_cmp(&b.distance_sq(pointer)))
            .map(|&(beat, _)| beat)
    }

    fn hit(&self, pointer: Pos2) -> EnvelopeHit {
        if let Some(beat) = self.point_at(pointer) {
            return EnvelopeHit::Point(beat);
        }
        for (left, right) in self.line().zip(self.line().skip(1)) {
            let vertical = self.stepped && (right.x - left.x).abs() < f32::EPSILON;
            let hit = if vertical {
                (pointer.x - left.x).abs() <= HIT_SLOP
                    && (left.y.min(right.y)..=left.y.max(right.y)).contains(&pointer.y)
            } else {
                (left.x..=right.x).contains(&pointer.x)
                    && (pointer.y - line_y(left, right, pointer.x)).abs() <= HIT_SLOP
            };
            if hit {
                return EnvelopeHit::Line;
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

const HIT_SLOP: f32 = 4.0;

fn line_y(left: Pos2, right: Pos2, x: f32) -> f32 {
    if left.x < right.x {
        egui::lerp(left.y..=right.y, (x - left.x) / (right.x - left.x))
    } else {
        left.y
    }
}

pub(super) struct ShownEnvelope<'a> {
    name: &'a str,
    label: Cow<'a, str>,
    insert_plugin: Option<(&'a str, &'a str)>,
    target: Option<AutomationTarget>,
    lane: Option<&'a AutomationLane>,
}

impl Timeline {
    pub(super) fn envelope<'a>(&'a self, project: &Project, track: &'a Track) -> ShownEnvelope<'a> {
        let name = self.shown_target(track);
        let lane = track.automation().iter().find(|lane| lane.target() == name);
        let param = lane.and_then(AutomationLane::param);
        let resolved = project.resolve_automation_target(track, name);
        let (target, label) = if let Some(param) = param {
            (
                resolved,
                param_catalog::label(&param.module, &param.name).into(),
            )
        } else if lane.is_none()
            && let Some((target, label)) = self.params.target(track, name)
        {
            (Some(target), label.into())
        } else {
            (resolved, Cow::Borrowed(name))
        };
        let insert_plugin = split_param_target(name)
            .and_then(|(insert, _)| insert)
            .and_then(|id| {
                let plugin = param
                    .map(|param| param.plugin.as_str())
                    .or_else(|| track.clap_insert(id).map(ff_core::ClapSound::clap_id))?;
                Some((id, plugin))
            });
        ShownEnvelope {
            name,
            label,
            insert_plugin,
            target,
            lane,
        }
    }

    pub(super) fn automation_pointer(
        &mut self,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
        project: &Project,
    ) -> Result<Option<TimelineAction>, ValueError> {
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = response.ctx.input(|input| input.pointer.press_origin())
            && let Some(Hit::Lane { index, .. }) =
                self.view.hit_test(response.rect, rows, tracks, origin)
        {
            let track = &tracks[index];
            let envelope = self.envelope(project, track);
            let lane = rows.lane(response.rect, index);
            if let Some(target) = envelope.target {
                let original = Envelope::visible(lane, self.view, target, envelope.lane, None)
                    .point_at(origin)
                    .and_then(|beat| envelope.point(beat));
                if original.is_some() || envelope.empty_param() {
                    let from = original.map_or(Ticks::ZERO, |point| point.beat());
                    self.breakpoint_drag = Some(BreakpointDrag {
                        track: track.id().to_owned(),
                        target: envelope.name.to_owned(),
                        original,
                        origin,
                        preview: PointPreview {
                            from,
                            beat: from,
                            value: target.base,
                        },
                    });
                }
            }
        }
        if let Some(drag) = self.breakpoint_drag.take() {
            return self.drag_breakpoint(drag, response, rows, tracks, project);
        }
        self.automation_click(response, rows, tracks, project)
    }

    fn drag_breakpoint(
        &mut self,
        mut drag: BreakpointDrag,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
        project: &Project,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let Some(index) = tracks.iter().position(|track| track.id() == drag.track) else {
            return Ok(None);
        };
        let envelope = self.envelope(project, &tracks[index]);
        let Some(target) = envelope.target.filter(|_| envelope.name == drag.target) else {
            return Ok(None);
        };
        let from = drag.preview.from;
        if envelope.point(from) != drag.original
            || (drag.original.is_none() && !envelope.empty_param())
        {
            return Ok(None);
        }
        let Some(pointer) = response.interact_pointer_pos() else {
            return Ok(None);
        };
        let (mods, down) = response
            .ctx
            .input(|input| (input.modifiers, input.pointer.primary_down()));
        let lane = rows.lane(response.rect, index);
        let delta = pointer - drag.origin;
        let axis = ValueAxis::new(lane, target);
        let snapped = || snap_beat(self.view.beat_at(pointer.x - lane.left()), mods.ctrl);
        let (beat, value) = if let Some(original) = drag.original {
            let beat = if delta.x.abs() < f32::EPSILON {
                from
            } else {
                envelope.moved_beat(from, snapped())?
            };
            let value = if delta.y.abs() < f32::EPSILON {
                original.value()
            } else {
                let y = axis.y(original.value()) + delta.y * if mods.shift { 0.1 } else { 1.0 };
                round_value(target, axis.value(y), mods.shift)
            };
            (beat, value)
        } else {
            (
                Ticks::try_from(snapped().max(0.0))?,
                round_value(target, axis.value(pointer.y), mods.shift),
            )
        };
        if response.drag_stopped_by(PointerButton::Primary) {
            let command = if let Some(original) = drag.original {
                let to = (beat != from).then_some(beat);
                let value = ((value - original.value()).abs() >= f64::EPSILON).then_some(value);
                if to.is_none() && value.is_none() {
                    return Ok(None);
                }
                Ok(Command::AutomationMove {
                    track: drag.track.clone(),
                    target: drag.target,
                    beat: from,
                    to,
                    value,
                })
            } else {
                envelope.add_point(&drag.track, beat, value)
            };
            self.follow_automation_cursor(beat);
            return Ok(Some(TimelineAction::Point {
                track: drag.track,
                next: PointAction::EditAutomation(command),
            }));
        } else if down {
            drag.preview = PointPreview { from, beat, value };
            self.breakpoint_drag = Some(drag);
        }
        Ok(None)
    }

    pub(super) fn breakpoint_preview(&self, track: &Track) -> Option<PointPreview> {
        let drag = self.breakpoint_drag.as_ref()?;
        (drag.track == track.id() && drag.target == self.shown_target(track))
            .then_some(drag.preview)
    }

    fn automation_click(
        &mut self,
        response: &Response,
        rows: Rows,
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
        let (index, beat) = match self.view.hit_test(pane, rows, tracks, pointer) {
            Some(Hit::Ruler { bar }) if primary => {
                return Ok(Some(TimelineAction::run(seek(bar)?)));
            }
            Some(Hit::Lane { index, beat, .. }) => (index, beat),
            _ => return Ok(None),
        };
        let track = &tracks[index];
        let bar = View::bar_of(beat);
        let envelope = self.envelope(project, track);
        let Some(target) = envelope.target else {
            if !primary {
                return Ok(None);
            }
            return Ok(Some(TimelineAction::Point {
                track: track.id().to_owned(),
                next: PointAction::Seek(seek(bar)?),
            }));
        };
        let lane = rows.lane(pane, index);
        let hit = Envelope::visible(lane, self.view, target, envelope.lane, None).hit(pointer);
        if !primary {
            return Ok(match hit {
                EnvelopeHit::Point(beat) => {
                    Some(envelope.edit(track.id(), beat, AutomationEdit::Remove)?)
                }
                _ => None,
            });
        }
        let mods = response.ctx.input(|input| input.modifiers);
        let beat = match hit {
            EnvelopeHit::Point(beat) => beat,
            _ => Ticks::try_from(snap_beat(beat, mods.ctrl))?,
        };
        let value = match hit {
            EnvelopeHit::Line => Some(envelope.value_at(beat.beats(), target)),
            EnvelopeHit::Empty if envelope.empty_param() => Some(round_value(
                target,
                ValueAxis::new(lane, target).value(pointer.y),
                mods.shift,
            )),
            EnvelopeHit::Empty if response.double_clicked_by(PointerButton::Primary) => Some(
                ValueAxis::new(lane, target)
                    .value(pointer.y)
                    .clamp(target.min, target.max),
            ),
            _ => None,
        };
        let next = match value {
            Some(value) => PointAction::EditAutomation(envelope.add_point(track.id(), beat, value)),
            None => PointAction::Seek(seek(bar)?),
        };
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

fn snap_beat(beat: f64, fine: bool) -> f64 {
    let step = if fine { 1.0 } else { Ticks::BAR.beats() };
    (beat / step).round() * step
}

fn narrow(target: AutomationTarget) -> bool {
    !target.stepped && target.unit.is_empty() && target.max - target.min <= 2.0
}

fn round_value(target: AutomationTarget, value: f64, fine: bool) -> f64 {
    let precision = if narrow(target) {
        if fine { 10_000.0 } else { 1000.0 }
    } else if target.unit == "dB" {
        10.0
    } else {
        1.0
    };
    ((value * precision).round() / precision).clamp(target.min, target.max)
}

impl ShownEnvelope<'_> {
    fn empty_param(&self) -> bool {
        self.lane.is_none() && split_param_target(self.name).is_some()
    }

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
            param: None,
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

    fn moved_beat(&self, beat: Ticks, to: f64) -> Result<Ticks, ValueError> {
        let low = self
            .neighbor(beat, true)
            .map_or(0.0, |prev| prev.beats() + Ticks::ONE.beats());
        let high = self
            .neighbor(beat, false)
            .map_or(f64::INFINITY, |next| next.beats() - Ticks::ONE.beats());
        Ticks::try_from(to.clamp(low, high))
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
                self.label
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
                    AutomationScale::Step => {
                        if step > 0.0 {
                            control.max
                        } else {
                            control.min
                        }
                    }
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
                        param: None,
                    }
                }
            }
            E::MovePoint(step) if point => {
                let to = self.moved_beat(beat, beat.beats() + step)?;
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

    pub(super) fn draw(&self, painter: &Painter, row: Rect, view: View, paint: EnvelopePaint<'_>) {
        let palette = paint.palette;
        let value = self.target.and_then(|target| {
            let color = if self.lane.is_some_and(AutomationLane::enabled) {
                palette.red
            } else {
                palette.muted
            };
            let envelope = Envelope::visible(row, view, target, self.lane, paint.preview);
            let hover = paint.hover.and_then(|pointer| envelope.point_at(pointer));
            let cursor = paint.preview.map(|point| point.beat).or(paint.cursor);
            envelope.draw(painter, color, cursor, palette.foreground);
            paint.preview.map(|point| point.value).or_else(|| {
                hover
                    .or(cursor)
                    .map(|beat| self.value_at(beat.beats(), target))
            })
        });
        if paint.cursor.is_some() || value.is_some() {
            self.readout(painter, row, value, paint);
        }
    }

    fn readout(&self, painter: &Painter, row: Rect, value: Option<f64>, paint: EnvelopePaint<'_>) {
        let EnvelopePaint {
            font,
            palette,
            effects,
            ..
        } = paint;
        let name = self.insert_plugin.map_or_else(
            || Cow::Borrowed(self.label.as_ref()),
            |(id, plugin)| {
                param_catalog::insert_label(
                    Plugin::name_for(effects, plugin).unwrap_or(id),
                    &self.label,
                )
                .into()
            },
        );
        let (label, color) = if let (Some(target), Some(value)) = (self.target, value) {
            let suffix = if self.lane.is_some_and(|lane| !lane.enabled()) {
                " off"
            } else {
                ""
            };
            let label = if split_param_target(self.name).is_some() {
                let precision = if narrow(target) { 4 } else { 0 };
                format!(
                    "{name} {value:.precision$} [{}..{}]{suffix}",
                    target.min, target.max
                )
            } else {
                let precision = usize::from(target.unit == "dB");
                format!("{name} {value:.precision$} {}{suffix}", target.unit)
            };
            (label, palette.foreground)
        } else {
            (format!("{name} unresolved"), palette.dark_foreground)
        };
        let galley = painter.layout_no_wrap(label, font.clone(), color);
        let origin = row.left_top() + vec2(4.0, 2.0);
        let plate = Rect::from_min_size(origin, galley.size()).expand2(vec2(2.0, 1.0));
        painter.rect_filled(plate, 0, palette.background);
        painter.galley(origin, galley, color);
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
                    stepped: false,
                },
            );
            for (value, y) in [(min, 53.0), (middle, 33.0), (max, 13.0)] {
                assert!((axis.y(value) - y).abs() < 1e-5);
                assert!((axis.value(y) - value).abs() < 1e-8);
            }
        }
    }
}
