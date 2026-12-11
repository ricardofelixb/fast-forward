use std::fmt;

use super::{BAND_COUNT, BandCoefficients, Cascade, EqSettings};
use crate::{effects::Stereo, ramp::Ramp};

// A fixed 1 MiB per EQ, including when the stream's rate changes.
const CAPACITY: usize = 1 << 17;
// Reserve one of the 16 target frames per live frame for the current input.
const REPLAY_PER_FRAME: usize = 15;

pub(super) struct History {
    frames: Box<[Stereo]>,
    head: usize,
    len: usize,
    truncated: bool,
}

impl History {
    pub(super) fn new() -> Self {
        Self {
            // A nonzero bit pattern touches the pages before audio starts.
            frames: vec![[-0.0; 2]; CAPACITY].into_boxed_slice(),
            head: 0,
            len: 0,
            truncated: false,
        }
    }

    pub(super) fn clear(&mut self) {
        self.len = 0;
        self.truncated = false;
    }

    pub(super) fn push(&mut self, frame: Stereo) {
        self.frames[self.head] = frame;
        self.head = (self.head + 1) & (CAPACITY - 1);
        self.truncated |= self.len == CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
    }

    fn past(&self, distance: usize) -> Stereo {
        self.frames[self.head.wrapping_sub(distance) & (CAPACITY - 1)]
    }
}

impl fmt::Debug for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("History")
            .field("len", &self.len)
            .field("truncated", &self.truncated)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(super) struct Replay {
    lag: usize,
    wait: usize,
}

enum ReplayStatus {
    Behind,
    Warming,
    Ready,
}

impl Replay {
    pub(super) fn new(history: &History, horizon: usize) -> Self {
        let lag = history.len.min(horizon);
        // At stream start there are no older samples to account for. If the
        // ring has overwritten them, keep warming on live frames after replay.
        let wait = if history.truncated {
            horizon.saturating_sub(lag)
        } else {
            0
        };
        Self { lag, wait }
    }

    fn frames_until_ready(&self) -> usize {
        // A frame that is still behind also adds one live frame to the lag.
        // Once the lag fits in one replay batch, the fade can start that frame.
        let catch_up = self
            .lag
            .saturating_sub(REPLAY_PER_FRAME)
            .div_ceil(REPLAY_PER_FRAME - 1);
        // The live warm-up clock runs during catch-up, not after it.
        catch_up.max(self.wait)
    }

    fn advance(&mut self, history: &History, mut process: impl FnMut(Stereo)) -> ReplayStatus {
        let replayed = self.lag.min(REPLAY_PER_FRAME);
        let remaining = self.lag - replayed;
        for distance in (remaining + 1..=self.lag).rev() {
            process(history.past(distance));
        }
        let caught_up = remaining == 0;
        // If still behind, process today's input from the ring on a later frame.
        self.lag = remaining + usize::from(!caught_up);
        let status = if !caught_up {
            ReplayStatus::Behind
        } else if self.wait > 0 {
            ReplayStatus::Warming
        } else {
            ReplayStatus::Ready
        };
        self.wait = self.wait.saturating_sub(1);
        status
    }
}

#[derive(Debug)]
pub(super) struct Transition {
    pub(super) target: EqSettings,
    pub(super) next: Cascade,
    replay: Option<Replay>,
    blend: Ramp<1>,
}

impl Transition {
    pub(super) fn new(
        target: &EqSettings,
        replay: Replay,
        coefficients: &[BandCoefficients; BAND_COUNT],
    ) -> Self {
        let mut blend = Ramp::new([0.0]);
        blend.set([1.0], target.fade_frames);
        Self {
            target: *target,
            next: Cascade::new(coefficients),
            replay: Some(replay),
            blend,
        }
    }

    pub(super) fn can_yield_to(&self, rate: u32, candidate: &Replay) -> bool {
        self.replay.as_ref().is_some_and(|current| {
            // A rate change invalidates in-flight replay. At the same rate,
            // both deadlines are relative to this frame; ties keep progress.
            self.target.rate != rate
                || candidate.frames_until_ready() < current.frames_until_ready()
        })
    }

    pub(super) fn process(
        &mut self,
        history: &History,
        input: [f64; 2],
        old: [f64; 2],
    ) -> ([f64; 2], bool) {
        if let Some(replay) = &mut self.replay {
            match replay.advance(history, |frame| {
                self.next.process(frame.map(f64::from));
            }) {
                ReplayStatus::Behind => return (old, false),
                ReplayStatus::Warming => {
                    self.next.process(input);
                    return (old, false);
                }
                ReplayStatus::Ready => self.replay = None,
            }
        }
        let next = self.next.process(input);
        let [mix] = self
            .blend
            .step()
            .expect("finished fades promote their target immediately");
        if mix >= 1.0 {
            return (next, true);
        }
        // Mix the complete responses so reciprocal bands keep cancelling.
        (
            std::array::from_fn(|ch| old[ch] + (next[ch] - old[ch]) * mix),
            false,
        )
    }
}
