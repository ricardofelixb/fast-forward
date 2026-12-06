use std::{
    f64::consts::{FRAC_PI_4, SQRT_2},
    sync::Arc,
};

use ff_core::{Project, Return, Track};

use crate::master::volume_gain;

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

#[expect(
    clippy::cast_possible_truncation,
    reason = "track gain is applied to f32 samples"
)]
pub(crate) fn strip_gains(project: &Project, track: &Track, ignore_mute: bool) -> [f32; 2] {
    if !ignore_mute && !project.audible(track) {
        return [0.0; 2];
    }
    let volume = 10.0_f32.powf(track.volume_db() as f32 / 20.0);
    pan_gains(track.pan()).map(|gain| volume * gain)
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
