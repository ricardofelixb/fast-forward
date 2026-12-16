//! Bounded handoff of the playing master from the callback to the session owner.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use ff_core::AbSide;
use rtrb::{Consumer, Producer, RingBuffer};
use serde::Serialize;

mod cue;
#[cfg(test)]
mod tests;

pub(crate) use cue::Heard;

pub(crate) const SECONDS: u32 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stamp {
    pub(crate) revision: u64,
    pub(crate) ab: Option<Ab>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct Ab {
    pub(crate) side: AbSide,
    pub(crate) match_gain_db: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Cause {
    Play,
    Loop,
    Seek,
    Edit,
    Tempo,
    Ab,
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Transport {
    Playing,
    Stopped,
    CountIn,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Callback {
    pub(crate) at: Instant,
    pub(crate) buffer: usize,
    pub(crate) offset: usize,
    pub(crate) frames: usize,
    pub(crate) transport: Transport,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub(crate) first: usize,
    pub(crate) frames: usize,
    pub(crate) beat: f64,
    pub(crate) tempo: f64,
    pub(crate) beats_per_frame: f64,
    pub(crate) stamp: Stamp,
    pub(crate) cause: Option<Cause>,
    pub(crate) missing: bool,
    callback: Option<Callback>,
    generation: u64,
}

impl Span {
    pub(crate) fn beat_at(self, offset: usize) -> f64 {
        self.beat + offset as f64 * self.beats_per_frame
    }

    fn end(self) -> usize {
        self.first + self.frames
    }

    fn clip(mut self, start: usize) -> Self {
        let skip = start.saturating_sub(self.first);
        self.beat = self.beat_at(skip);
        self.frames -= skip;
        self.first += skip;
        self
    }
}

// A consistent watermark for the two queues, including drops at the very end
// of playback. Only the callback writes. The owner can skip a busy watermark.
#[derive(Debug, Default)]
struct Progress {
    version: AtomicU64,
    copied: AtomicUsize,
    dropped: AtomicUsize,
    reset_at: AtomicUsize,
    generation: AtomicU64,
    nanos: AtomicU64,
}

#[derive(Debug)]
pub(crate) struct HistoryTap {
    samples: Producer<[f32; 2]>,
    spans: Producer<Span>,
    progress: Arc<Progress>,
    epoch: Instant,
    end: usize,
    dropped: usize,
    published: usize,
    rate: u32,
    reset_at: usize,
    generation: u64,
    next: Option<Cause>,
    prior: Option<(Stamp, f64)>,
}

#[derive(Debug)]
pub(crate) struct MasterHistory {
    samples: Consumer<[f32; 2]>,
    spans: Consumer<Span>,
    progress: Arc<Progress>,
    epoch: Instant,
    rate: u32,
    ring: Box<[[f32; 2]]>,
    segments: VecDeque<Span>,
    callbacks: VecDeque<Span>,
    idle: VecDeque<Span>,
    end: usize,
    reset_at: usize,
    generation: u64,
    requested_generation: u64,
    newest: Duration,
}

pub(crate) struct Window {
    pub(crate) samples: Vec<[f32; 2]>,
    pub(crate) segments: Vec<Span>,
    pub(crate) rate: u32,
    pub(crate) generation: u64,
    pub(crate) ended_ago_s: f64,
}

pub(crate) fn channel(rate: u32) -> (HistoryTap, MasterHistory) {
    let (send, samples) = RingBuffer::new(rate as usize);
    let (describe, spans) = RingBuffer::new(1024);
    let progress = Arc::new(Progress::default());
    let epoch = Instant::now();
    (
        HistoryTap {
            samples: send,
            spans: describe,
            progress: Arc::clone(&progress),
            epoch,
            end: 0,
            dropped: 0,
            published: 0,
            rate,
            reset_at: 0,
            generation: 0,
            next: Some(Cause::Play),
            prior: None,
        },
        MasterHistory {
            samples,
            spans,
            progress,
            epoch,
            rate,
            ring: vec![[0.0; 2]; SECONDS as usize * rate as usize].into_boxed_slice(),
            segments: VecDeque::new(),
            callbacks: VecDeque::new(),
            idle: VecDeque::new(),
            end: 0,
            reset_at: 0,
            generation: 0,
            requested_generation: 0,
            newest: Duration::ZERO,
        },
    )
}

impl HistoryTap {
    pub(crate) fn reset(&mut self) {
        self.generation += 1;
        self.reset_at = self.end;
        self.next = Some(Cause::Play);
        self.prior = None;
        self.publish(None);
    }

    pub(crate) fn split(&mut self, cause: Cause) {
        // Coincident boundaries have no audio between them. Prefer the transport command.
        if !matches!(
            (self.next, cause),
            (Some(Cause::Play), _) | (Some(Cause::Seek), Cause::Loop)
        ) {
            self.next = Some(cause);
        }
    }

    pub(crate) fn capture(
        &mut self,
        samples: &[[f32; 2]],
        beat: f64,
        tempo: f64,
        stamp: Stamp,
        callback: Callback,
    ) {
        let first = self.end;
        self.end += samples.len();
        if self.spans.is_full() || self.samples.push_entire_slice(samples).is_err() {
            self.dropped += samples.len();
            return;
        }
        let changed = match self.prior.replace((stamp, tempo)) {
            Some((_, old_tempo)) if old_tempo.to_bits() != tempo.to_bits() => Some(Cause::Tempo),
            Some((old, _)) if old.ab != stamp.ab => Some(Cause::Ab),
            Some((old, _)) if old.revision != stamp.revision => Some(Cause::Edit),
            _ => None,
        };
        let cause = self.next.take().or(changed);
        self.spans
            .push(Span {
                first,
                frames: samples.len(),
                beat,
                tempo,
                beats_per_frame: tempo / 60.0 / f64::from(self.rate),
                stamp,
                cause,
                missing: false,
                callback: Some(callback),
                generation: self.generation,
            })
            .expect("only this producer fills checked descriptor slots");
    }

    pub(crate) fn idle(&mut self, callback: Callback) {
        // This record describes what was heard but stores no stopped or count-in audio.
        let _ = self.spans.push(Span {
            first: self.end,
            frames: 0,
            beat: 0.0,
            tempo: 0.0,
            beats_per_frame: 0.0,
            stamp: Stamp::default(),
            cause: None,
            missing: false,
            callback: Some(callback),
            generation: self.generation,
        });
    }

    pub(crate) fn finish(&mut self, at: Instant) {
        if self.end != self.published {
            self.publish(Some(at));
        }
    }

    fn publish(&mut self, at: Option<Instant>) {
        let shared = &self.progress;
        shared.version.fetch_add(1, SeqCst);
        shared.reset_at.store(self.reset_at, SeqCst);
        shared.generation.store(self.generation, SeqCst);
        shared.copied.store(self.end - self.dropped, SeqCst);
        shared.dropped.store(self.dropped, SeqCst);
        if let Some(at) = at {
            let nanos = at.saturating_duration_since(self.epoch).as_nanos();
            shared
                .nanos
                .store(u64::try_from(nanos).unwrap_or(u64::MAX), SeqCst);
        }
        shared.version.fetch_add(1, SeqCst);
        self.published = self.end;
    }
}

impl MasterHistory {
    pub(crate) fn invalidate(&mut self) {
        self.requested_generation += 1;
    }

    pub(crate) fn drain(&mut self) {
        let version = self.progress.version.load(SeqCst);
        let copied = self.progress.copied.load(SeqCst);
        let dropped = self.progress.dropped.load(SeqCst);
        let reset_at = self.progress.reset_at.load(SeqCst);
        let generation = self.progress.generation.load(SeqCst);
        let nanos = self.progress.nanos.load(SeqCst);
        if !version.is_multiple_of(2) || version != self.progress.version.load(SeqCst) {
            return;
        }
        let end = copied + dropped;
        if generation != self.generation {
            self.generation = generation;
            self.segments.clear();
            self.callbacks.clear();
            self.idle.clear();
            self.end = reset_at;
            self.reset_at = reset_at;
        }
        let start = end.saturating_sub(self.ring.len()).max(reset_at);
        while let Ok(&span) = self.spans.peek() {
            if span.end() > end {
                break;
            }
            let _ = self.spans.pop();
            if span.frames == 0 {
                if span.generation == generation {
                    self.idle.push_back(span);
                }
                continue;
            }
            if span.end() <= start || span.generation != generation {
                self.samples
                    .read_chunk(span.frames)
                    .expect("descriptor follows its samples")
                    .commit_all();
                continue;
            }
            self.callbacks.push_back(span);
            let saved = span.clip(start);
            self.gap(saved.first, Some(saved), start);
            let chunk = self
                .samples
                .read_chunk(span.frames)
                .expect("descriptor follows its samples");
            store(
                &mut self.ring,
                saved.first,
                chunk.into_iter().skip(saved.first - span.first),
            );
            self.push(saved);
        }
        self.gap(end, None, start);
        while self
            .segments
            .front()
            .is_some_and(|span| span.end() <= start)
        {
            self.segments.pop_front();
        }
        if let Some(first) = self.segments.front_mut() {
            *first = first.clip(start);
        }
        while self
            .callbacks
            .front()
            .is_some_and(|span| span.end() <= start)
        {
            self.callbacks.pop_front();
        }
        if let Some(at) = self
            .idle
            .back()
            .and_then(|span| span.callback)
            .map(|callback| callback.at)
        {
            while self
                .idle
                .front()
                .and_then(|span| span.callback)
                .is_some_and(|callback| {
                    at.saturating_duration_since(callback.at) > Duration::from_secs(2)
                })
            {
                self.idle.pop_front();
            }
        }
        self.newest = Duration::from_nanos(nanos);
    }

    fn gap(&mut self, to: usize, next: Option<Span>, start: usize) {
        let first = self.end.max(start);
        if to <= first {
            return;
        }
        let prior = self.segments.back().copied();
        let mut gap = prior.or(next).unwrap_or_else(|| Span {
            first,
            frames: 0,
            beat: 0.0,
            tempo: 0.0,
            beats_per_frame: 0.0,
            stamp: Stamp::default(),
            cause: Some(Cause::Gap),
            missing: true,
            callback: None,
            generation: self.generation,
        });
        gap.beat = prior.map_or(gap.beat, |span| span.beat_at(first - span.first));
        gap.first = first;
        gap.frames = to - first;
        gap.cause = Some(Cause::Gap);
        gap.missing = true;
        gap.callback = None;
        store(
            &mut self.ring,
            first,
            std::iter::repeat_n([0.0; 2], gap.frames),
        );
        self.push(gap);
    }

    fn push(&mut self, mut span: Span) {
        self.end = span.end();
        if let Some(last) = self.segments.back_mut()
            && last.end() == span.first
            && (span.cause.is_none() || span.missing)
            && span.missing == last.missing
        {
            last.frames += span.frames;
        } else {
            // If there was no transport change, recovery is a gap boundary, not a new play.
            span.cause.get_or_insert_with(|| {
                if self.segments.back().is_some_and(|last| last.missing) {
                    Cause::Gap
                } else {
                    Cause::Play
                }
            });
            self.segments.push_back(span);
        }
    }

    pub(crate) fn window(&mut self, seconds: f64) -> Option<Window> {
        self.drain();
        if self.generation < self.requested_generation || self.end == self.reset_at {
            return None;
        }
        let age = self
            .epoch
            .elapsed()
            .saturating_sub(self.newest)
            .as_secs_f64();
        self.copy_window(seconds, self.end, age)
    }

    fn copy_window(&self, seconds: f64, end: usize, ended_ago_s: f64) -> Option<Window> {
        let requested = ff_dsp::frames(seconds, self.rate).clamp(1, self.ring.len());
        let start = end.saturating_sub(requested).max(self.start());
        let len = end.checked_sub(start).filter(|len| *len > 0)?;
        let slot = start % self.ring.len();
        let first = len.min(self.ring.len() - slot);
        let mut samples = Vec::with_capacity(len);
        samples.extend_from_slice(&self.ring[slot..slot + first]);
        samples.extend_from_slice(&self.ring[..len - first]);
        Some(Window {
            samples,
            rate: self.rate,
            generation: self.generation,
            ended_ago_s,
            segments: self
                .segments
                .iter()
                .filter(|span| span.end() > start && span.first < end)
                .map(|span| {
                    let mut span = span.clip(start);
                    span.frames = span.frames.min(end - span.first);
                    span
                })
                .collect(),
        })
    }
}

fn store(ring: &mut [[f32; 2]], start: usize, samples: impl Iterator<Item = [f32; 2]>) {
    let (before, after) = ring.split_at_mut(start % ring.len());
    for (slot, sample) in after.iter_mut().chain(before).zip(samples) {
        *slot = sample;
    }
}
