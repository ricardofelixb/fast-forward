use std::fmt;

use super::{BAND_COUNT, EqSettings, Section, process_cascade};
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
struct Replay {
    lag: usize,
    wait: usize,
}

enum ReplayStatus {
    Behind,
    Warming,
    Ready,
}

impl Replay {
    fn new(history: &History, horizon: usize) -> Self {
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
    pub(super) next: [Section; BAND_COUNT],
    replay: Option<Replay>,
    blend: Ramp<1>,
}

impl Transition {
    pub(super) fn new(target: EqSettings, history: &History) -> Self {
        let mut blend = Ramp::new([0.0]);
        blend.set([1.0], target.fade_frames);
        Self {
            target,
            next: target.coefficients.map(Section::new),
            replay: Some(Replay::new(history, target.warm_frames)),
            blend,
        }
    }

    pub(super) fn is_warming(&self) -> bool {
        self.replay.is_some()
    }

    pub(super) fn process(
        &mut self,
        history: &History,
        input: [f64; 2],
        old: [f64; 2],
    ) -> ([f64; 2], bool) {
        if let Some(replay) = &mut self.replay {
            match replay.advance(history, |frame| {
                process_cascade(&mut self.next, frame.map(f64::from));
            }) {
                ReplayStatus::Behind => return (old, false),
                ReplayStatus::Warming => {
                    process_cascade(&mut self.next, input);
                    return (old, false);
                }
                ReplayStatus::Ready => self.replay = None,
            }
        }
        let next = process_cascade(&mut self.next, input);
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
