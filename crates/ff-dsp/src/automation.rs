use std::{mem, ops::Range, sync::Arc};

use ff_clap::{AUTOMATION_EVENTS, BLOCK_FRAMES, ParamEdge};
use ff_core::{
    AutomationScale, Block, BlockKind, ControlOwner, EqControl, Insert, InsertEffect, Lane, Track,
    block_automation_limit, split_eq_target, split_param_target,
};

use crate::{eq::EqValues, strip::mixer_lane};

#[derive(Clone, Copy, Debug)]
pub(crate) struct AutomationFrame {
    pub(crate) project_frame: usize,
    pub(crate) frames_per_beat: f64,
}

/// Evaluates a lane at an absolute project frame, independent of the render range.
pub(crate) fn value_at_frame(lane: &Lane, time: AutomationFrame, scale: AutomationScale) -> f64 {
    lane.value_at(time.project_frame as f64 / time.frames_per_beat, scale)
}

pub(crate) fn hold_lane(track: &Track) -> Option<&Lane> {
    mixer_lane(ControlOwner::Track(track), "hold")
}

/// As with scheduled note-offs, a pedal edge takes effect on its rounded frame.
pub(crate) fn hold_position(lane: &Lane, due: impl Fn(f64) -> bool) -> usize {
    lane.points()
        .partition_point(|point| due(point.beat().beats()))
}

pub(crate) fn hold_down(lane: &Lane, position: usize) -> bool {
    position > 0 && lane.points()[position - 1].value() > 0.0
}

pub(crate) fn block_lanes<'a>(
    owner: ControlOwner<'a>,
    block: &Block,
) -> impl Iterator<Item = (&'static str, &'a Lane)> {
    native_lanes(owner, block.id(), block.kind())
}

pub(crate) fn native_lanes<'a>(
    owner: ControlOwner<'a>,
    id: &str,
    kind: BlockKind,
) -> impl Iterator<Item = (&'static str, &'a Lane)> {
    kind.spec().params.iter().filter_map(move |param| {
        if param.name == "cutoff" || block_automation_limit(kind, param.name).is_some() {
            return None;
        }
        let id = format!("{id}.{}", param.name);
        Some((
            param.name,
            owner
                .lanes()
                .iter()
                .find(|lane| lane.enabled() && lane.target() == id)?,
        ))
    })
}

#[derive(Debug, Default)]
pub(crate) struct BlockLanes(Box<[(&'static str, Lane)]>);

impl BlockLanes {
    pub(crate) fn new(owner: ControlOwner<'_>, block: &Block) -> Self {
        Self::prepare(block_lanes(owner, block))
    }

    pub(crate) fn prepare<'a>(lanes: impl Iterator<Item = (&'static str, &'a Lane)>) -> Self {
        Self(lanes.map(|(name, lane)| (name, lane.clone())).collect())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.0.iter().any(|(param, _)| *param == name)
    }

    pub(crate) fn value(&self, name: &str, time: AutomationFrame) -> Option<f64> {
        let (_, lane) = self.0.iter().find(|(param, _)| *param == name)?;
        Some(value_at_frame(lane, time, AutomationScale::Linear))
    }
}

pub(crate) fn song_block_end(frame: usize) -> usize {
    frame.saturating_add(BLOCK_FRAMES - frame % BLOCK_FRAMES)
}

/// Whether lanes that update filter coefficients once per song block need a
/// new value at `time`: on the first frame, after a seek or tempo change, or
/// in a new block.
pub(crate) fn block_update_due(last: Option<AutomationFrame>, time: AutomationFrame) -> bool {
    last.is_none_or(|last| {
        time.project_frame < last.project_frame
            || time.project_frame >= song_block_end(last.project_frame)
            || time.frames_per_beat.to_bits() != last.frames_per_beat.to_bits()
    })
}

// Return the next changed edge. The caller advances the span and supplies the
// emitted value to continue, or passes None to seed a discontinuous span.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "breakpoints round to integer song frames"
)]
fn next_param_edge(
    lane: &Lane,
    id: u32,
    mut span: Range<usize>,
    frames_per_beat: f64,
    last: Option<f64>,
) -> Option<ParamEdge> {
    let at = |point: &ff_core::Point| (point.beat().beats() * frames_per_beat).round() as usize;
    let mut points = &lane.points()[lane
        .points()
        .partition_point(|point| at(point) < span.start)..];
    while !span.is_empty() {
        let grid = if span.start.is_multiple_of(BLOCK_FRAMES) {
            span.start
        } else {
            song_block_end(span.start)
        };
        let frame = if last.is_none() {
            span.start
        } else {
            points.first().map_or(grid, |point| grid.min(at(point)))
        };
        if frame >= span.end {
            break;
        }
        let count = points.partition_point(|point| at(point) <= frame);
        let value = points[..count].last().map_or_else(
            || {
                value_at_frame(
                    lane,
                    AutomationFrame {
                        project_frame: frame,
                        frames_per_beat,
                    },
                    AutomationScale::Linear,
                )
            },
            ff_core::Point::value,
        );
        points = &points[count..];
        if let Some(edge) = param_edge(lane, id, frame, value, last) {
            return Some(edge);
        }
        if points.is_empty() {
            break;
        }
        span.start = frame + 1;
    }
    None
}

fn param_edge(
    lane: &Lane,
    id: u32,
    frame: usize,
    value: f64,
    last: Option<f64>,
) -> Option<ParamEdge> {
    let param = lane.param()?;
    let value = if param.stepped { value.round() } else { value }.clamp(param.min, param.max);
    last.is_none_or(|last| (last - value).abs() > 0.0)
        .then_some(ParamEdge { frame, id, value })
}

#[derive(Debug)]
pub(crate) struct ParamLane {
    lane: Lane,
    id: u32,
    last: Option<f64>,
    cursor: Option<usize>,
    pending: Option<ParamEdge>,
}

pub(crate) fn resolved_params<'a>(
    track: &'a Track,
    insert: Option<&'a str>,
) -> impl Iterator<Item = (u32, &'a Lane)> {
    owner_params(ControlOwner::Track(track), insert)
}

pub(crate) fn owner_params<'a>(
    owner: ControlOwner<'a>,
    insert: Option<&'a str>,
) -> impl Iterator<Item = (u32, &'a Lane)> + use<'a> {
    let plugin = owner.clap(insert).map(ff_core::ClapSound::clap_id);
    owner.lanes().iter().filter_map(move |lane| {
        let param = lane.param()?;
        let (owner, id) = split_param_target(lane.target())?;
        if !lane.enabled() || owner != insert || plugin != Some(param.plugin.as_str()) {
            return None;
        }
        let id = id.parse().ok()?;
        (id != u32::MAX).then_some((id, lane))
    })
}

pub(crate) fn prepare_params(track: &Track, insert: Option<&str>) -> Option<Arc<[ParamLane]>> {
    prepare_owner_params(ControlOwner::Track(track), insert)
}

pub(crate) fn prepare_owner_params(
    owner: ControlOwner<'_>,
    insert: Option<&str>,
) -> Option<Arc<[ParamLane]>> {
    let lanes: Arc<[_]> = owner_params(owner, insert)
        .map(|(id, lane)| ParamLane {
            lane: lane.clone(),
            id,
            last: None,
            cursor: None,
            pending: None,
        })
        .collect();
    (!lanes.is_empty()).then_some(lanes)
}

#[derive(Debug)]
pub(crate) struct EqLane {
    band: usize,
    control: EqControl,
    lane: Lane,
}

pub(crate) fn enabled_eq_lanes<'a>(
    track: &'a Track,
    insert: &'a Insert,
) -> impl Iterator<Item = (usize, EqControl, &'a Lane)> {
    let lanes = if matches!(insert.effect(), InsertEffect::Eq { .. }) {
        track.automation()
    } else {
        &[]
    };
    lanes
        .iter()
        .filter(|lane| lane.enabled())
        .filter_map(move |lane| {
            let (id, band, control) = split_eq_target(lane.target())?;
            // A gain lane is ignored by pass sections, but may still drive the
            // outgoing peak or shelf during a shape edit's crossfade.
            (id == insert.id()).then_some((band, control, lane))
        })
}

pub(crate) fn prepare_eq_lanes(track: &Track, insert: &Insert) -> Box<[EqLane]> {
    enabled_eq_lanes(track, insert)
        .map(|(band, control, lane)| EqLane {
            band,
            control,
            lane: lane.clone(),
        })
        .collect()
}

pub(crate) fn eq_values(lanes: &[EqLane], time: AutomationFrame) -> EqValues {
    let mut values = EqValues::default();
    for EqLane {
        band,
        control,
        lane,
    } in lanes
    {
        let (value, scale) = match control {
            EqControl::Frequency => (
                &mut values[*band].frequency_hz,
                AutomationScale::Exponential,
            ),
            EqControl::Gain => (&mut values[*band].gain_db, AutomationScale::Linear),
            EqControl::Q => (&mut values[*band].q, AutomationScale::Linear),
        };
        *value = Some(value_at_frame(lane, time, scale));
    }
    values
}

impl ParamLane {
    fn scan(&mut self, span: &Range<usize>, frames_per_beat: f64) {
        let start = self.cursor.unwrap_or(span.start);
        if self.pending.is_none() && start < span.end {
            self.pending = next_param_edge(
                &self.lane,
                self.id,
                start..span.end,
                frames_per_beat,
                self.last,
            );
            self.cursor = Some(self.pending.map_or(span.end, |edge| edge.frame + 1));
        }
    }
}

#[derive(Debug)]
pub(crate) struct ParamSchedule {
    pub(crate) lanes: Option<Arc<[ParamLane]>>,
    edges: Vec<ParamEdge>,
    window: usize,
    sent: usize,
    block_cursor: usize,
}

impl ParamSchedule {
    pub(crate) fn new(lanes: Option<Arc<[ParamLane]>>) -> Self {
        Self {
            lanes,
            edges: Vec::with_capacity(AUTOMATION_EVENTS),
            window: 0,
            sent: 0,
            block_cursor: 0,
        }
    }

    fn lanes_mut(lanes: &mut Option<Arc<[ParamLane]>>) -> &mut [ParamLane] {
        lanes.as_mut().map_or(&mut [], |lanes| {
            Arc::get_mut(lanes).expect("prepared param lanes transfer exclusive ownership")
        })
    }

    pub(crate) fn reset(&mut self) {
        self.sent = 0;
        self.block_cursor = 0;
        for lane in Self::lanes_mut(&mut self.lanes) {
            lane.last = None;
            lane.cursor = None;
            lane.pending = None;
        }
    }

    /// Inserts sample once per processor block, even if it starts off the song grid.
    pub(crate) fn at_block_start(
        &mut self,
        time: AutomationFrame,
        mix_frame: usize,
    ) -> &[ParamEdge] {
        self.edges.clear();
        let lanes = Self::lanes_mut(&mut self.lanes);
        let len = lanes.len();
        let (before, after) = lanes.split_at_mut(self.block_cursor);
        for lane in after.iter_mut().chain(before) {
            let value = value_at_frame(&lane.lane, time, AutomationScale::Linear);
            if let Some(edge) = param_edge(&lane.lane, lane.id, mix_frame, value, lane.last) {
                self.edges.push(edge);
                lane.last = Some(edge.value);
            }
            self.block_cursor = (self.block_cursor + 1) % len;
            if self.edges.len() == AUTOMATION_EVENTS {
                break;
            }
        }
        &self.edges
    }

    pub(crate) fn refill(
        &mut self,
        span: Range<usize>,
        frames_per_beat: f64,
        mix_start: usize,
        playing: bool,
    ) -> &[ParamEdge] {
        self.edges.clear();
        // Short callbacks may split a song window, but cannot spend its budget twice.
        let window = span.start / BLOCK_FRAMES;
        if !playing || window != self.window {
            self.window = window;
            self.sent = 0;
        }
        let lanes = Self::lanes_mut(&mut self.lanes);
        for lane in &mut *lanes {
            lane.scan(&span, frames_per_beat);
        }
        // A full block leaves each unserved lane's candidate and cursor intact.
        for _ in self.sent..AUTOMATION_EVENTS {
            let Some((lane, edge)) = lanes
                .iter_mut()
                .filter_map(|lane| {
                    let edge = lane.pending?;
                    Some((lane, edge))
                })
                .min_by_key(|(_, edge)| edge.frame)
            else {
                break;
            };
            self.edges.push(ParamEdge {
                frame: mix_start + edge.frame.saturating_sub(span.start),
                ..edge
            });
            lane.last = Some(edge.value);
            lane.pending = None;
            lane.scan(&span, frames_per_beat);
        }
        self.sent += self.edges.len();
        &self.edges
    }
}

pub(crate) fn cutoff_lane<'a>(track: &'a Track, block: &Block) -> Option<&'a Lane> {
    if block.kind() != BlockKind::Filter {
        return None;
    }
    track
        .automation()
        .iter()
        .find(|lane| lane.enabled() && lane.target().strip_suffix(".cutoff") == Some(block.id()))
}

#[derive(Debug, Default)]
pub(crate) struct Cutoff {
    pub(crate) lane: Option<Arc<Lane>>,
    fade: Option<CutoffFade>,
}

#[derive(Debug)]
struct CutoffFade {
    from: f64,
    left: usize,
    frames: usize,
}

impl Cutoff {
    fn target(&self, time: AutomationFrame, base: f64) -> f64 {
        self.lane.as_ref().map_or(base, |lane| {
            value_at_frame(lane, time, AutomationScale::Exponential)
        })
    }

    pub(crate) fn step(&mut self, time: AutomationFrame, base: f64) -> Option<f64> {
        if self.lane.is_none() && self.fade.is_none() {
            return None;
        }
        let target = self.target(time, base);
        let Some(fade) = &mut self.fade else {
            return Some(target);
        };
        fade.left = fade.left.saturating_sub(1);
        let value = fade.value(target);
        if fade.left == 0 {
            self.fade = None;
        }
        Some(value)
    }

    pub(crate) fn replace(
        &mut self,
        lane: &mut Option<Arc<Lane>>,
        time: AutomationFrame,
        base: f64,
        frames: usize,
    ) {
        let target = self.target(time, base);
        let from = self.fade.as_ref().map_or(target, |fade| fade.value(target));
        // Give the caller the displaced lane to retire off the callback thread.
        mem::swap(lane, &mut self.lane);
        self.fade = Some(CutoffFade {
            from,
            left: frames,
            frames,
        });
    }

    pub(crate) fn snap(&mut self) {
        if let Some(fade) = &mut self.fade {
            // Still write the target on the next sample, even if the lane was removed.
            fade.left = 0;
        }
    }
}

impl CutoffFade {
    fn value(&self, target: f64) -> f64 {
        if self.left == 0 {
            target
        } else {
            target + (self.from - target) * (self.left as f64 / self.frames as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(stepped: bool, points: &[(f64, f64)]) -> Lane {
        serde_json::from_value(serde_json::json!({
            "target": "param:1", "enabled": true,
            "param": {"plugin": "ff.fixture", "name": "Level", "module": "Amp",
                      "min": 0.0, "max": 1.0, "default": 1.0, "stepped": stepped},
            "points": points.iter().map(|&(beat, value)| serde_json::json!({
                "beat": beat, "value": value,
            })).collect::<Vec<_>>(),
        }))
        .expect("test lane JSON has all fields")
    }

    #[test]
    fn parameter_edges_follow_the_song_grid_and_rounded_breakpoints() {
        let lane = lane(false, &[(0.0, 0.0), (0.75, 1.0), (2.0, 0.0)]);
        let mut last = Some(0.0);
        let mut span = 19..220;
        let mut emitted = Vec::new();
        while let Some(edge) = next_param_edge(&lane, 1, span.clone(), 101.0, last) {
            emitted.push(edge.frame);
            if edge.frame == 76 {
                assert_eq!(edge.value.to_bits(), 1.0_f64.to_bits());
            }
            span.start = edge.frame + 1;
            last = Some(edge.value);
        }
        assert_eq!(emitted, [64, 76, 128, 192, 202]);
        let after_seek = next_param_edge(&lane, 1, 203..204, 101.0, None).unwrap();
        assert_eq!(after_seek.frame, 203);
        assert_eq!(after_seek.value.to_bits(), 0.0_f64.to_bits());
        assert!(next_param_edge(&lane, 1, 203..320, 101.0, last).is_none());
    }

    #[test]
    fn overflow_waits_for_the_next_song_block_even_in_short_callbacks() {
        let lanes = (0..129)
            .map(|id| ParamLane {
                lane: lane(false, &[(0.0, 0.25)]),
                id,
                last: None,
                pending: None,
                cursor: None,
            })
            .collect();
        let mut schedule = ParamSchedule::new(Some(lanes));
        let first = schedule.refill(0..31, 128.0, 0, true);
        assert_eq!(first.len(), AUTOMATION_EVENTS);
        assert!(first.iter().all(|edge| edge.frame == 0));
        assert!(schedule.refill(31..64, 128.0, 31, true).is_empty());
        let [remaining] = schedule.refill(64..95, 128.0, 64, true) else {
            panic!("one parameter should remain");
        };
        assert_eq!((remaining.frame, remaining.id), (64, 128));
    }

    #[test]
    fn parameter_edges_round_and_clamp_before_checking_for_changes() {
        let lane = lane(true, &[(0.0, -1.0), (2.0, 2.0)]);
        let first = next_param_edge(&lane, 1, 0..256, 128.0, None).unwrap();
        assert_eq!(first.frame, 0);
        assert_eq!(first.value.to_bits(), 0.0_f64.to_bits());
        let next = next_param_edge(&lane, 1, 1..320, 128.0, Some(first.value)).unwrap();
        assert_eq!(next.frame, 128);
        assert_eq!(next.value.to_bits(), 1.0_f64.to_bits());
        assert!(next_param_edge(&lane, 1, 129..320, 128.0, Some(next.value)).is_none());
    }
}
