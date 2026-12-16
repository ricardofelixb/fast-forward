use std::{collections::VecDeque, f64::consts::PI, mem};

use ff_core::ControlOwner;

use crate::{
    automation::AutomationFrame,
    effects::Stereo,
    frames,
    ramp::Ramp,
    strip::{MixerLanes, linear_value, mixer_lanes},
};

// The largest f32 at or below 10^(-1/20).
const CEILING: f32 = 0.891_250_9;

// Keep room for output and meter rounding. A separate comparison tolerance
// avoids chasing forecasts that differ by a rounded sample.
const FIR_CEILING: f64 = 0.891_23;
const FORECAST_CEILING: f64 = 0.891_24;

/// Master gain and a stereo-linked, true-peak lookahead limiter.
#[derive(Debug)]
pub struct Master {
    gains: Ramp<2>,
    pub(crate) lanes: MixerLanes,
    enabled: bool,
    delay: Box<[(Stereo, f64)]>,
    minimum: VecDeque<(usize, f64)>,
    true_peak: TruePeak,
    index: usize,
    gain: f64,
    release: f64,
    min_gain: f64,
}

impl Master {
    /// Allocates a 1 ms delay, the matching gain window and the FIR history.
    pub fn new(master: &ff_core::Master, rate: u32) -> Self {
        let latency = frames(0.001, rate).max(1);
        Self {
            gains: Ramp::new(master_gains(master)),
            lanes: mixer_lanes(ControlOwner::Master(master), "limiter.gain"),
            enabled: master.limiter,
            delay: vec![([0.0; 2], 1.0); latency].into_boxed_slice(),
            minimum: VecDeque::with_capacity(latency + 1),
            true_peak: TruePeak::new(rate, latency),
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
        self.process_at(frame, None)
    }

    pub(crate) fn process_at(&mut self, frame: Stereo, time: Option<AutomationFrame>) -> Stereo {
        self.gains.step();
        let mut gains = self.gains.value;
        if let Some(time) = time {
            for (gain, lane) in gains.iter_mut().zip(&self.lanes) {
                if let Some(lane) = lane {
                    *gain = volume_gain_f64(linear_value(lane, time));
                }
            }
        }
        let [volume, drive] = gains;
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
        let driven = frame.map(|sample| scale_sample(sample, drive));
        let sample_gain = gain_at_peak(sample_peak(driven), f64::from(CEILING));
        let fir_gain = gain_at_peak(self.true_peak.push(driven, self.index), FIR_CEILING);
        let gain = sample_gain.min(fir_gain);
        if gain < 1.0 {
            // Date the FIR peak by its newest tap. It arrives before any of
            // its taps leave the delay, and holds until the last one leaves.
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
        let proposed = target.min(1.0 - (1.0 - self.gain) * self.release);
        let delayed = if self.enabled {
            delayed.map(|sample| scale_sample(sample, delayed_drive))
        } else {
            delayed
        };
        let gain = if self.enabled {
            proposed.min(gain_at_peak(sample_peak(delayed), f64::from(CEILING)))
        } else {
            proposed
        };
        if self.index <= latency {
            // The initial delay is all zeros, before input frame zero.
            return delayed;
        }
        let (output, gain) = self
            .true_peak
            .output(delayed, gain, self.gain, self.enabled, first);
        self.gain = gain;
        self.min_gain = self.min_gain.min(gain);
        output
    }
}

fn sample_peak(frame: Stereo) -> f64 {
    f64::from(frame[0].abs().max(frame[1].abs()))
}

fn gain_at_peak(peak: f64, ceiling: f64) -> f64 {
    if peak > ceiling { ceiling / peak } else { 1.0 }
}

// BS.1770 Annex 2's 4x polyphase method, with a Hann-windowed sinc.
// Phase zero is the original sample, checked separately. The fractional
// phases match the 4x ebur128 meter below 96 kHz. At 96 kHz the longer
// kernel's half phase matches that meter's 2x interpolation.
#[derive(Debug)]
struct TruePeak {
    taps: Box<[[f64; 3]]>,
    input: Box<[Phases]>,
    // Completed input windows, indexed by their newest frame in the delay.
    complete: Box<[Phases]>,
    // The taps that already left the delay, with and without limiting.
    emitted: Box<[Phases]>,
    emitted_raw: Box<[Phases]>,
    enabled_frames: usize,
}

type Phases = [[f64; 2]; 3];
const EMPTY_PHASES: Phases = [[0.0; 2]; 3];

impl TruePeak {
    #[expect(clippy::cast_possible_truncation, reason = "match f32 meter taps")]
    fn new(rate: u32, latency: usize) -> Self {
        let span = if rate < 96_000 { 12 } else { 24 };
        let available = u16::try_from(latency).unwrap_or(u16::MAX).saturating_add(1);
        let span = span.min(available & !1);
        let length = f64::from(span);
        let taps = (0..span)
            .map(|tap| {
                [0.25, 0.5, 0.75].map(|phase| {
                    let position = f64::from(tap) + phase;
                    let window = 0.5 * (1.0 - (2.0 * PI * position / length).cos());
                    let radians = PI * (position - length * 0.5);
                    f64::from((window * radians.sin() / radians) as f32)
                })
            })
            .collect();
        Self {
            taps,
            input: vec![EMPTY_PHASES; usize::from(span)].into_boxed_slice(),
            complete: vec![EMPTY_PHASES; latency + 1].into_boxed_slice(),
            emitted: vec![EMPTY_PHASES; usize::from(span)].into_boxed_slice(),
            emitted_raw: vec![EMPTY_PHASES; usize::from(span)].into_boxed_slice(),
            enabled_frames: usize::from(span) - 1,
        }
    }

    fn push(&mut self, frame: Stereo, index: usize) -> f64 {
        add_taps(&mut self.input, &self.taps, frame);
        let window = index % self.complete.len();
        self.complete[window] = self.input[0];
        let peak = self.input[0]
            .iter()
            .flatten()
            .fold(0.0_f64, |peak, sample| peak.max(sample.abs()));
        advance_taps(&mut self.input);
        peak
    }

    fn output(
        &mut self,
        frame: Stereo,
        gain: f64,
        previous: f64,
        enabled: bool,
        index: usize,
    ) -> (Stereo, f64) {
        let gain = if enabled {
            let gain = self.safe_gain(frame, gain, previous, index);
            self.enabled_frames = (self.enabled_frames + 1).min(self.taps.len() - 1);
            gain
        } else {
            self.enabled_frames = 0;
            gain
        };
        let output = frame.map(|sample| scale_sample(sample, gain));
        add_taps(&mut self.emitted_raw, &self.taps, frame);
        add_taps(&mut self.emitted, &self.taps, output);
        advance_taps(&mut self.emitted_raw);
        advance_taps(&mut self.emitted);
        (output, gain)
    }

    fn forecasts(&self, index: usize) -> impl Iterator<Item = (f64, f64)> + '_ {
        // Ignore windows that reach back into bypassed audio: the limiter
        // cannot undo peaks from frames that went out while bypassed.
        let skip = self.taps.len() - 1 - self.enabled_frames;
        self.emitted
            .iter()
            .zip(&self.emitted_raw)
            .enumerate()
            .skip(skip)
            .flat_map(move |(offset, (emitted, raw))| {
                let complete = &self.complete[(index + offset) % self.complete.len()];
                emitted
                    .iter()
                    .flatten()
                    .zip(raw.iter().flatten().zip(complete.iter().flatten()))
                    .map(|(&past, (&past_raw, &full))| (past, full - past_raw))
            })
    }

    fn safe_gain(&self, frame: Stereo, gain: f64, previous: f64, index: usize) -> f64 {
        // Forecast complete windows with emitted taps at their actual gain
        // and queued taps at a shared gain. Correct before those taps play.
        if self
            .forecasts(index)
            .all(|(past, remaining)| (past + gain * remaining).abs() <= FORECAST_CEILING)
        {
            return gain;
        }
        let mut low = 0.0_f64;
        let mut high = gain_at_peak(sample_peak(frame), f64::from(CEILING));
        // Intersect the gain ranges that keep |past + gain * remaining|
        // under the ceiling. A lower bound preserves needed cancellation.
        for (past, remaining) in self.forecasts(index) {
            let magnitude = remaining.abs();
            if magnitude > 0.0 {
                let directed = past * remaining.signum();
                low = low.max((-FORECAST_CEILING - directed) / magnitude);
                high = high.min((FORECAST_CEILING - directed) / magnitude);
            }
        }
        if low <= high && high > 0.0 {
            gain.clamp(low, high)
        } else if self.forecasts(index).all(|(past, remaining)| {
            (past + previous * remaining).abs() <= FORECAST_CEILING + 0.000_001
        }) && sample_peak(frame) * previous <= f64::from(CEILING)
        {
            // Rounding a committed frame can make the interval empty by a
            // fraction of a sample. Hold the last gain if it still fits.
            previous
        } else {
            gain
        }
    }
}

fn add_taps(pending: &mut [Phases], taps: &[[f64; 3]], frame: Stereo) {
    let [left, right] = frame.map(f64::from);
    for (phases, taps) in pending.iter_mut().zip(taps) {
        for (sum, &tap) in phases.iter_mut().zip(taps) {
            sum[0] += left * tap;
            sum[1] += right * tap;
        }
    }
}

fn advance_taps(pending: &mut [Phases]) {
    // Slot zero's newest tap just arrived. The next slot will finish on
    // the next frame; the last slot starts with no earlier contributions.
    pending.rotate_left(1);
    if let Some(last) = pending.last_mut() {
        *last = EMPTY_PHASES;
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

#[cfg(test)]
mod tests {
    use super::Master;

    #[test]
    fn reenabling_limiting_does_not_duck_to_near_silence() {
        let mut settings = ff_core::Project::new("limiter bypass").master().clone();
        settings.limiter = false;
        let mut master = Master::new(&settings, 48_000);
        for i in 0..480_u16 {
            if i == 202 {
                master.change([1.0; 2], true, 480);
            }
            let phase = std::f64::consts::TAU * 1000.0 * f64::from(i) / 48_000.0;
            #[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
            let sample = (1.2 * phase.sin()) as f32;
            let frame = master.process([sample, 0.1]);
            if i >= 202 {
                assert!(frame[1] > 0.06, "frame {i}, output {frame:?}");
            }
        }
        assert!(master.max_reduction_db().is_finite());
    }
}
