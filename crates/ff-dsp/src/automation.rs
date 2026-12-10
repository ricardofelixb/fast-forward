use std::{mem, sync::Arc};

use ff_core::{AutomationScale, Block, BlockKind, Lane, Track};

#[derive(Clone, Copy)]
pub(crate) struct AutomationFrame {
    pub(crate) project_frame: usize,
    pub(crate) frames_per_beat: f64,
}

/// Evaluates a lane at an absolute project frame, independent of the render range.
pub(crate) fn value_at_frame(lane: &Lane, time: AutomationFrame, scale: AutomationScale) -> f64 {
    lane.value_at(time.project_frame as f64 / time.frames_per_beat, scale)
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
        .unwrap()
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

impl CutoffFade {
    fn value(&self, target: f64) -> f64 {
        if self.left == 0 {
            target
        } else {
            target + (self.from - target) * (self.left as f64 / self.frames as f64)
        }
    }
}
