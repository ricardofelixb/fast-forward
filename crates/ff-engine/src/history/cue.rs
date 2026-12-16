use std::time::{Duration, Instant};

use ff_dsp::{frames, speech_onset::BandEnvelope};

use super::{Callback, MasterHistory, Span, Transport, Window};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Heard {
    pub(crate) frame: usize,
    pub(crate) beat: f64,
    pub(crate) revision: u64,
    pub(crate) generation: u64,
    pub(crate) transport: Transport,
    pub(crate) buffer: Duration,
}

impl Callback {
    fn heard(self, rate: u32) -> Instant {
        self.at + duration(self.buffer + self.offset, rate)
    }
}

fn duration(frames: usize, rate: u32) -> Duration {
    Duration::from_secs_f64(frames as f64 / f64::from(rate))
}

impl MasterHistory {
    pub(super) fn start(&self) -> usize {
        self.end.saturating_sub(self.ring.len()).max(self.reset_at)
    }

    pub(crate) fn retains(&self, heard: Heard) -> bool {
        self.generation >= self.requested_generation
            && self.generation == heard.generation
            && (self.start()..self.end).contains(&heard.frame)
    }

    fn before(
        &self,
        spans: &std::collections::VecDeque<Span>,
        at: Instant,
    ) -> Option<(Span, Callback)> {
        spans.iter().rev().find_map(|&span| {
            let callback = span.callback?;
            (callback.heard(self.rate) <= at).then_some((span, callback))
        })
    }

    pub(crate) fn heard(&self, at: Instant) -> Option<Heard> {
        if self.generation < self.requested_generation {
            return None;
        }
        let playing = self.before(&self.callbacks, at);
        let idle = self.before(&self.idle, at);
        let (span, clock) = playing
            .into_iter()
            .chain(idle)
            .max_by_key(|(_, clock)| clock.heard(self.rate))?;
        let elapsed = at.duration_since(clock.heard(self.rate));
        // Hardware callbacks jitter. Allow the preceding frame in a gap of at most one buffer.
        if elapsed > duration(clock.frames + clock.buffer, self.rate) {
            return None;
        }
        let frame = if clock.transport == Transport::Playing {
            span.first + frames(elapsed.as_secs_f64(), self.rate).min(span.frames - 1)
        } else {
            span.first.checked_sub(1)?
        };
        let segment = self
            .segments
            .iter()
            .rev()
            .find(|segment| frame >= segment.first)?;
        (!segment.missing && frame < segment.end()).then(|| Heard {
            frame,
            beat: segment.beat_at(frame - segment.first),
            revision: segment.stamp.revision,
            generation: self.generation,
            transport: clock.transport,
            buffer: duration(clock.buffer, self.rate),
        })
    }

    pub(crate) fn cue_window(
        &self,
        heard: Heard,
        at: Instant,
        now: Instant,
        seconds: f64,
    ) -> Option<Window> {
        let (end, ended) = if heard.transport == Transport::Playing {
            let target = at + Duration::from_secs(1);
            let (span, clock) = self.before(&self.callbacks, target)?;
            let start = clock.heard(self.rate);
            let offset =
                frames(target.duration_since(start).as_secs_f64(), self.rate).min(span.frames);
            (span.first + offset, start + duration(offset, self.rate))
        } else {
            let end = heard.frame + 1;
            let span = self
                .callbacks
                .iter()
                .rev()
                .find(|span| (span.first..span.end()).contains(&heard.frame))?;
            (
                end,
                span.callback?.heard(self.rate) + duration(end - span.first, self.rate),
            )
        };
        self.copy_window(
            seconds,
            end,
            now.saturating_duration_since(ended).as_secs_f64(),
        )
    }

    pub(crate) fn master_rise(&self, at: Instant) -> f64 {
        let Some(start) = at.checked_sub(Duration::from_millis(150)) else {
            return 0.0;
        };
        let end = at + Duration::from_millis(150);
        let first = self
            .before(&self.callbacks, start)
            .map_or_else(|| self.start(), |(span, _)| span.first);
        let index = self.callbacks.partition_point(|span| span.first < first);
        let mut spans = self.callbacks.iter().skip(index).peekable();
        let mut current = None;
        let mut band = BandEnvelope::new(self.rate);
        let mut floor = f64::INFINITY;
        let mut rise: f64 = 0.0;
        let from = start + Duration::from_millis(100);
        for frame in 0..frames(end.duration_since(start).as_secs_f64(), self.rate) {
            let t = start + duration(frame, self.rate);
            while spans.peek().is_some_and(|span| {
                span.callback
                    .is_some_and(|clock| clock.heard(self.rate) <= t)
            }) {
                current = spans.next();
            }
            let sample = current
                .and_then(|span| {
                    let elapsed = t.duration_since(span.callback?.heard(self.rate));
                    let offset = frames(elapsed.as_secs_f64(), self.rate);
                    (offset < span.frames && span.first + offset >= self.start())
                        .then(|| self.ring[(span.first + offset) % self.ring.len()])
                })
                .map_or(0.0, |[left, right]| {
                    f64::from(left).midpoint(f64::from(right))
                });
            if let Some(level) = band.push(sample) {
                if t < from {
                    // Warm up the filters without counting rises before the guard window.
                    floor = level;
                } else {
                    rise = rise.max(level - floor);
                    floor = floor.min(level);
                }
            }
        }
        rise
    }
}
