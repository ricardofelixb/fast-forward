use std::{
    f64::consts::{FRAC_PI_4, SQRT_2},
    sync::Arc,
};

use ff_core::{Lane, Return, Track};

use crate::{
    automation::value_at_frame,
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

pub(crate) fn volume_lane(track: &Track) -> Option<&Lane> {
    track
        .automation()
        .iter()
        .find(|lane| lane.enabled() && lane.target() == "volume")
}

pub(crate) fn automated_gain(lane: &Lane, frame: usize, frames_per_beat: f64) -> f64 {
    volume_gain_f64(value_at_frame(lane, frame, frames_per_beat))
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

#[derive(Debug)]
pub(crate) struct VolumeLane {
    lane: Lane,
    frames_per_beat: f64,
}

impl VolumeLane {
    pub(crate) fn for_track(track: &Track, frames_per_beat: f64) -> Option<Self> {
        Some(Self {
            lane: volume_lane(track)?.clone(),
            frames_per_beat,
        })
    }

    pub(crate) fn apply(&self, out: Stereo, pan: Stereo, frame: usize) -> Stereo {
        apply_volume(
            out,
            pan,
            automated_gain(&self.lane, frame, self.frames_per_beat),
        )
    }
}

pub(crate) fn send_gains(track: &Track, returns: &[Arc<Return>]) -> Box<[f32]> {
    returns
        .iter()
        .map(|ret| {
            track
                .sends()
                .iter()
                .find(|send| send.return_id() == ret.id())
                .map_or(0.0, |send| volume_gain(send.level_db()))
        })
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct Sends {
    current: Box<[f32]>,
    target: Option<Box<[f32]>>,
    left: usize,
}

impl Sends {
    pub(crate) fn new(current: Box<[f32]>) -> Self {
        Self {
            current,
            ..Self::default()
        }
    }

    pub(crate) fn for_layout(target: Box<[f32]>) -> Self {
        Self {
            current: vec![0.0; target.len()].into_boxed_slice(),
            target: Some(target),
            left: 0,
        }
    }

    pub(crate) fn remap(&mut self, old: &Self, previous: &[Option<usize>], fade: usize) {
        let target = self
            .target
            .as_deref()
            .expect("a prepared layout has send targets");
        let old_target = old.target.as_deref().unwrap_or(&old.current);
        let mut changed = false;
        for ((current, &target), &index) in self.current.iter_mut().zip(target).zip(previous) {
            let (level, goal) = index.map_or((0.0, 0.0), |i| (old.current[i], old_target[i]));
            *current = level;
            changed |= goal.to_bits() != target.to_bits();
        }
        self.left = if changed { fade } else { old.left };
    }

    pub(crate) fn set(&mut self, target: Box<[f32]>, fade: usize) -> Option<Box<[f32]>> {
        self.left = fade;
        self.target.replace(target)
    }

    pub(crate) fn step(&mut self) -> &[f32] {
        if self.left > 0 {
            let target = self
                .target
                .as_deref()
                .expect("an active send fade has targets");
            if self.left == 1 {
                self.current.copy_from_slice(target);
            } else {
                for (gain, &target) in self.current.iter_mut().zip(target) {
                    *gain += (target - *gain) / self.left as f32;
                }
            }
            self.left -= 1;
        }
        &self.current
    }

    pub(crate) fn retired(&mut self) -> Option<Box<[f32]>> {
        if self.left == 0 {
            self.target.take()
        } else {
            None
        }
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
