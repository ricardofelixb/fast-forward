use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use ff_core::TEMPO;

const MAX_GAP: Duration = Duration::from_secs(2);
const WINDOW: usize = 4;

/// Estimates a quarter-note tempo from the latest taps in a run.
#[derive(Debug, Default)]
pub struct TapTempo {
    previous: Option<Instant>,
    intervals: VecDeque<Duration>,
}

impl TapTempo {
    /// Registers a tap. The first tap, including after a gap over two seconds, has no BPM yet.
    pub fn tap(&mut self, now: Instant) -> Option<f64> {
        let interval = self
            .previous
            .replace(now)
            .and_then(|previous| now.checked_duration_since(previous));
        let Some(interval) = interval.filter(|&interval| interval <= MAX_GAP) else {
            self.intervals.clear();
            return None;
        };
        if self.intervals.len() == WINDOW {
            self.intervals.pop_front();
        }
        self.intervals.push_back(interval);
        let (seconds, count) = self.intervals.iter().fold((0.0, 0.0), |(sum, count), gap| {
            (sum + gap.as_secs_f64(), count + 1.0)
        });
        let bpm = 60.0 * count / seconds;
        Some(((bpm * 10.0).round() / 10.0).clamp(*TEMPO.start(), *TEMPO.end()))
    }
}
