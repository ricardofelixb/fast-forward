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

impl CutoffFade {
    fn value(&self, target: f64) -> f64 {
        if self.left == 0 {
            target
        } else {
            target + (self.from - target) * (self.left as f64 / self.frames as f64)
        }
    }
}
