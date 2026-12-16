use std::{
    f64::consts::{FRAC_PI_4, SQRT_2},
    sync::Arc,
};

use ff_core::{AutomationScale, ControlOwner, Lane, Return, Track};

use crate::{
    automation::{AutomationFrame, value_at_frame},
    effects::Stereo,
    master::{volume_gain, volume_gain_f64},
};

#[expect(
    clippy::cast_possible_truncation,
    reason = "pan gains are applied to f32 samples"
)]
pub(crate) fn pan_gains(pan: f64) -> [f32; 2] {
    match pan {
        0.0 => [1.0; 2],
        1.0 => [0.0, std::f32::consts::SQRT_2],
        _ => {
            let (sin, cos) = ((pan + 1.0) * FRAC_PI_4).sin_cos();
            [(SQRT_2 * cos) as f32, (SQRT_2 * sin) as f32]
        }
    }
}

pub(crate) fn strip_gains(track: &Track) -> [f32; 2] {
    let volume = base_gain(track);
    pan_gains(track.pan()).map(|gain| volume * gain)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "track gain is applied to f32 samples"
)]
pub(crate) fn base_gain(track: &Track) -> f32 {
    10.0_f32.powf(track.volume_db() as f32 / 20.0)
}

pub(crate) fn mixer_lane<'a>(owner: ControlOwner<'a>, target: &str) -> Option<&'a Lane> {
    owner
        .lanes()
        .iter()
        .find(|lane| lane.enabled() && lane.target() == target)
}

pub(crate) fn volume_lane(track: &Track) -> Option<&Lane> {
    mixer_lane(ControlOwner::Track(track), "volume")
}

pub(crate) type MixerLanes = [Option<Arc<Lane>>; 2];

pub(crate) fn mixer_lanes(owner: ControlOwner<'_>, second: &str) -> MixerLanes {
    ["volume", second].map(|id| mixer_lane(owner, id).cloned().map(Arc::new))
}

pub(crate) fn linear_value(lane: &Lane, time: AutomationFrame) -> f64 {
    value_at_frame(lane, time, AutomationScale::Linear)
}

pub(crate) fn automated_gain(lane: &Lane, project_frame: usize, frames_per_beat: f64) -> f64 {
    let time = AutomationFrame {
        project_frame,
        frames_per_beat,
    };
    volume_gain_f64(value_at_frame(lane, time, AutomationScale::Linear))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "round once at the output sample to preserve gain near the fade floor"
)]
pub(crate) fn apply_volume(out: Stereo, pan: Stereo, volume: f64) -> Stereo {
    [
        (f64::from(out[0]) * f64::from(pan[0]) * volume) as f32,
        (f64::from(out[1]) * f64::from(pan[1]) * volume) as f32,
    ]
}

// A lane replaces its base send, even when there isn't a base send at all.
fn send_target<'a>(track: &'a Track, id: &str) -> (f32, Option<&'a Lane>) {
    let lane = track
        .automation()
        .iter()
        .find(|lane| lane.enabled() && lane.target().strip_prefix("send.") == Some(id));
    let base = if lane.is_some() {
        0.0
    } else {
        track
            .sends()
            .iter()
            .find(|send| send.return_id() == id)
            .map_or(0.0, |send| volume_gain(send.level_db()))
    };
    (base, lane)
}

#[derive(Debug, Default)]
pub(crate) struct Sends(Box<[SendSlot]>);

#[derive(Debug)]
struct SendSlot {
    base: f32,
    lane: Option<Lane>,
    changed: bool,
    last_gain: f32,
    fade: Option<SendFade>,
}

#[derive(Clone, Copy, Debug)]
struct SendFade {
    source: f32,
    left: usize,
    length: usize,
}

impl SendSlot {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "send gains are applied to f32 return inputs"
    )]
    fn gain_at(&self, time: AutomationFrame) -> f32 {
        self.lane.as_ref().map_or(self.base, |lane| {
            automated_gain(lane, time.project_frame, time.frames_per_beat) as f32
        })
    }

    fn step(&mut self, time: AutomationFrame) -> f32 {
        let target = self.gain_at(time);
        self.last_gain = if let Some(fade) = &mut self.fade {
            fade.left -= 1;
            if fade.left == 0 {
                self.fade = None;
                target
            } else {
                let mix = (fade.length - fade.left) as f32 / fade.length as f32;
                fade.source + (target - fade.source) * mix
            }
        } else {
            target
        };
        self.last_gain
    }
}

impl Sends {
    pub(crate) fn new(track: &Track, returns: &[Arc<Return>], old: &Track) -> Self {
        Self(
            returns
                .iter()
                .map(|ret| {
                    let (base, lane) = send_target(track, ret.id());
                    // Compare points on the session thread, not during the swap.
                    let changed = !std::ptr::eq(track, old) && {
                        let (old_base, old_lane) = send_target(old, ret.id());
                        base.to_bits() != old_base.to_bits() || lane != old_lane
                    };
                    SendSlot {
                        base,
                        lane: lane.cloned(),
                        changed,
                        last_gain: base,
                        fade: None,
                    }
                })
                .collect(),
        )
    }

    pub(crate) fn changed(&self) -> bool {
        self.0.iter().any(|slot| slot.changed)
    }

    pub(crate) fn feeds(&self, index: usize) -> bool {
        self.0
            .get(index)
            .is_some_and(|slot| slot.lane.is_some() || slot.base != 0.0)
    }

    pub(crate) fn remap(
        &mut self,
        old: &Self,
        previous: impl Iterator<Item = Option<usize>>,
        time: AutomationFrame,
        length: usize,
    ) {
        for (slot, index) in self.0.iter_mut().zip(previous) {
            let old = index.map(|i| &old.0[i]);
            if let Some(old) = old.filter(|_| !slot.changed) {
                slot.last_gain = old.last_gain;
                slot.fade = old.fade;
            } else if old.is_some() || slot.lane.is_some() || slot.base != 0.0 {
                let source = old.map_or(0.0, |old| {
                    if old.fade.is_some() {
                        old.last_gain
                    } else {
                        old.gain_at(time)
                    }
                });
                slot.last_gain = source;
                slot.fade = Some(SendFade {
                    source,
                    left: length,
                    length,
                });
            }
        }
    }

    pub(crate) fn step(&mut self, time: AutomationFrame) -> impl Iterator<Item = f32> + '_ {
        self.0.iter_mut().map(move |slot| slot.step(time))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_is_exact_at_centre_and_has_constant_power() {
        assert_eq!(pan_gains(0.0).map(f32::to_bits), [1.0_f32.to_bits(); 2]);
        let [left, right] = pan_gains(-1.0);
        assert!((left - std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!(right.abs() < 1e-6);
        for step in -100..=100 {
            let [left, right] = pan_gains(f64::from(step) / 100.0);
            assert!((left * left + right * right - 2.0).abs() < 1e-6);
        }
    }
}
