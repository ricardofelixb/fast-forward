use std::{collections::VecDeque, mem};

use crate::{effects::Stereo, frames, ramp::Ramp};

// The largest f32 at or below 10^(-1/20).
const CEILING: f32 = 0.891_250_9;

/// Master gain and a stereo-linked, sample-peak lookahead limiter.
#[derive(Debug)]
pub struct Master {
    gains: Ramp<2>,
    enabled: bool,
    delay: Box<[(Stereo, f64)]>,
    minimum: VecDeque<(usize, f64)>,
    index: usize,
    gain: f64,
    release: f64,
    min_gain: f64,
}

impl Master {
    /// Allocates a 1 ms delay and the matching minimum-gain window.
    pub fn new(master: &ff_core::Master, rate: u32) -> Self {
        let latency = frames(0.001, rate).max(1);
        Self {
            gains: Ramp::new(master_gains(master)),
            enabled: master.limiter,
            delay: vec![([0.0; 2], 1.0); latency].into_boxed_slice(),
            minimum: VecDeque::with_capacity(latency + 1),
            index: 0,
            gain: 1.0,
            release: (-1.0 / (0.1 * f64::from(rate))).exp(),
            min_gain: 1.0,
        }
    }

    /// The delay in frames, including when bypassed.
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    /// The largest attenuation since construction, in nonpositive dB.
    pub fn max_reduction_db(&self) -> f64 {
        20.0 * self.min_gain.log10()
    }

    #[expect(clippy::cast_possible_truncation, reason = "meter readings use f32")]
    pub(crate) fn reduction_db(&self) -> f32 {
        (20.0 * self.gain.log10()) as f32
    }

    pub(crate) fn limiter_gain(&self) -> f64 {
        self.gain
    }

    pub(crate) fn change(&mut self, gains: [f64; 2], limiter: bool, fade: usize) {
        if self.enabled && !limiter {
            // Start the release at the net gain of the next queued frame, not
            // the undelayed ramp value. Bypass can attenuate but never boost.
            let (_, drive) = self.delay[self.index % self.latency()];
            self.gain = (self.gain * drive).min(1.0);
        } else if !self.enabled && limiter {
            // While bypassed the applied drive was unity, regardless of its setting.
            self.gains.value[1] = 1.0;
        }
        self.gains.set(gains, fade);
        self.enabled = limiter;
    }

    /// Delays one stereo frame and applies master volume and limiting.
    pub fn process(&mut self, frame: Stereo) -> Stereo {
        self.gains.step();
        let [volume, drive] = self.gains.value;
        let frame = frame.map(|sample| scale_sample(sample, volume));
        let drive = if self.enabled { drive } else { 1.0 };
        let latency = self.latency();
        // Keep drive separate so bypass also skips it for frames already in the delay.
        let (delayed, delayed_drive) =
            mem::replace(&mut self.delay[self.index % latency], (frame, drive));
        let first = self.index.saturating_sub(latency);
        if self
            .minimum
            .front()
            .is_some_and(|&(index, _)| index < first)
        {
            self.minimum.pop_front();
        }
        let peak = scale_sample(frame[0].abs().max(frame[1].abs()), drive);
        if peak > CEILING {
            let gain = f64::from(CEILING) / f64::from(peak);
            // A newer, lower gain will stay in the window longer.
            while self.minimum.back().is_some_and(|&(_, old)| old >= gain) {
                self.minimum.pop_back();
            }
            self.minimum.push_back((self.index, gain));
        }
        self.index += 1;
        let target = if self.enabled {
            self.minimum.front().map_or(1.0, |&(_, gain)| gain)
        } else {
            1.0
        };
        // Attack as the peak enters the window. Do not release past the
        // minimum until it has left, including the frame being output now.
        self.gain = target.min(1.0 - (1.0 - self.gain) * self.release);
        self.min_gain = self.min_gain.min(self.gain);
        let delayed = if self.enabled {
            delayed.map(|sample| scale_sample(sample, delayed_drive))
        } else {
            delayed
        };
        if self.gain < 1.0 {
            delayed.map(|sample| scale_sample(sample, self.gain))
        } else {
            delayed
        }
    }
}

#[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
fn scale_sample(sample: f32, gain: f64) -> f32 {
    (f64::from(sample) * gain) as f32
}

#[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
pub(crate) fn volume_gain(db: f64) -> f32 {
    volume_gain_f64(db) as f32
}

pub(crate) fn master_gains(master: &ff_core::Master) -> [f64; 2] {
    [
        f64::from(volume_gain(master.volume_db)),
        volume_gain_f64(master.limiter_gain_db),
    ]
}

pub(crate) fn volume_gain_f64(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}
