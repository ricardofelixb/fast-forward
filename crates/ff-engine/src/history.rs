//! Bounded handoff of the playing master from the callback to the session owner.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use ff_core::AbSide;
use rtrb::{Consumer, Producer, RingBuffer, chunks::WriteChunk};
use serde::Serialize;

#[cfg(test)]
mod tests;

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

#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub(crate) first: usize,
    pub(crate) frames: usize,
    pub(crate) beat: f64,
    pub(crate) tempo: f64,
    pub(crate) beats_per_frame: f64,
    pub(crate) stamp: Stamp,
    pub(crate) cause: Cause,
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
    end: AtomicU64,
    reset_at: AtomicU64,
    generation: AtomicU64,
    nanos: AtomicU64,
}

#[derive(Debug)]
pub(crate) struct HistoryTap {
    samples: Producer<[f32; 2]>,
    spans: Producer<Descriptor>,
    progress: Arc<Progress>,
    epoch: Instant,
    end: usize,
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
    spans: Consumer<Descriptor>,
    progress: Arc<Progress>,
    epoch: Instant,
    rate: u32,
    ring: Box<[[f32; 2]]>,
    segments: VecDeque<Span>,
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
        self.publish();
    }

    pub(crate) fn split(&mut self, cause: Cause) {
        if self.next != Some(Cause::Play) || cause == Cause::Play {
            self.next = Some(cause);
        }
    }

    pub(crate) fn begin(
        &mut self,
        frames: usize,
        beat: f64,
        tempo: f64,
        stamp: Stamp,
    ) -> Option<(WriteChunk<'_, [f32; 2]>, PendingSpan<'_>)> {
        let first = self.end;
        self.end += frames;
        let changed = match self.prior.replace((stamp, tempo)) {
            Some((_, old_tempo)) if old_tempo.to_bits() != tempo.to_bits() => Some(Cause::Tempo),
            Some((old, _)) if old.ab != stamp.ab => Some(Cause::Ab),
            Some((old, _)) if old.revision != stamp.revision => Some(Cause::Edit),
            _ => None,
        };
        if self.spans.is_full() {
            return None;
        }
        let chunk = self.samples.write_chunk(frames).ok()?;
        let boundary = self.next.take().or(changed);
        let span = Span {
            first,
            frames,
            beat,
            tempo,
            beats_per_frame: tempo / 60.0 / f64::from(self.rate),
            stamp,
            cause: boundary.unwrap_or(Cause::Play),
        };
        Some((
            chunk,
            PendingSpan(
                &mut self.spans,
                Descriptor {
                    span,
                    boundary: boundary.is_some(),
                },
            ),
        ))
    }

    pub(crate) fn finish(&mut self) {
        if self.end != self.published {
            self.publish();
        }
    }

    fn publish(&mut self) {
        let shared = &self.progress;
        shared.version.fetch_add(1, SeqCst);
        shared.reset_at.store(self.reset_at as u64, SeqCst);
        shared.generation.store(self.generation, SeqCst);
        shared.end.store(self.end as u64, SeqCst);
        shared.nanos.store(
            u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX),
            SeqCst,
        );
        shared.version.fetch_add(1, SeqCst);
        self.published = self.end;
    }
}

// The callback commits the audio slots first, then publishes their descriptor.
// Continuations have no cause until the owner merges them into a segment.
#[derive(Clone, Copy, Debug)]
struct Descriptor {
    span: Span,
    boundary: bool,
}

pub(crate) struct PendingSpan<'a>(&'a mut Producer<Descriptor>, Descriptor);

impl PendingSpan<'_> {
    pub(crate) fn commit(self) {
        self.0
            .push(self.1)
            .expect("the only producer reserved a descriptor");
    }
}

impl MasterHistory {
    pub(crate) fn invalidate(&mut self) {
        self.requested_generation += 1;
    }

    pub(crate) fn drain(&mut self) {
        let version = self.progress.version.load(SeqCst);
        let end = index(self.progress.end.load(SeqCst));
        let reset_at = index(self.progress.reset_at.load(SeqCst));
        let generation = self.progress.generation.load(SeqCst);
        let nanos = self.progress.nanos.load(SeqCst);
        if version % 2 != 0 || version != self.progress.version.load(SeqCst) {
            return;
        }
        if generation != self.generation {
            self.generation = generation;
            self.segments.clear();
            self.end = reset_at;
            self.reset_at = reset_at;
        }
        let start = end.saturating_sub(self.ring.len()).max(reset_at);
        while let Ok(&Descriptor { span, boundary }) = self.spans.peek() {
            if span.end() > end {
                break;
            }
            let _ = self.spans.pop();
            if span.end() <= start {
                self.samples
                    .read_chunk(span.frames)
                    .expect("descriptor follows its samples")
                    .commit_all();
                continue;
            }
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
            self.push(saved, !boundary);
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
        self.newest = Duration::from_nanos(nanos);
    }

    fn gap(&mut self, to: usize, next: Option<Span>, start: usize) {
        let first = self.end.max(start);
        if to <= first {
            return;
        }
        let prior = self.segments.back().copied();
        let mut gap = prior.or(next).unwrap_or(Span {
            first,
            frames: 0,
            beat: 0.0,
            tempo: 0.0,
            beats_per_frame: 0.0,
            stamp: Stamp::default(),
            cause: Cause::Gap,
        });
        gap.beat = prior.map_or(gap.beat, |span| span.beat_at(first - span.first));
        gap.first = first;
        gap.frames = to - first;
        gap.cause = Cause::Gap;
        store(
            &mut self.ring,
            first,
            std::iter::repeat_n([0.0; 2], gap.frames),
        );
        self.push(gap, false);
    }

    fn push(&mut self, span: Span, continuation: bool) {
        self.end = span.end();
        if let Some(last) = self.segments.back_mut()
            && last.end() == span.first
            && ((span.cause == Cause::Gap && last.cause == Cause::Gap)
                || (continuation && last.cause != Cause::Gap))
        {
            last.frames += span.frames;
        } else {
            self.segments.push_back(span);
        }
    }

    pub(crate) fn window(&mut self, seconds: f64) -> Option<Window> {
        self.drain();
        if self.generation < self.requested_generation || self.end == self.reset_at {
            return None;
        }
        let requested = ff_dsp::frames(seconds, self.rate).clamp(1, self.ring.len());
        let start = self.end.saturating_sub(requested).max(self.reset_at);
        let len = self.end - start;
        let slot = start % self.ring.len();
        let first = len.min(self.ring.len() - slot);
        let mut samples = Vec::with_capacity(len);
        samples.extend_from_slice(&self.ring[slot..slot + first]);
        samples.extend_from_slice(&self.ring[..len - first]);
        Some(Window {
            samples,
            rate: self.rate,
            generation: self.generation,
            ended_ago_s: self
                .epoch
                .elapsed()
                .saturating_sub(self.newest)
                .as_secs_f64(),
            segments: self
                .segments
                .iter()
                .filter(|span| span.end() > start)
                .map(|span| span.clip(start))
                .collect(),
        })
    }
}

fn index(frame: u64) -> usize {
    usize::try_from(frame).expect("frame indices were published from usize")
}

fn store(ring: &mut [[f32; 2]], start: usize, samples: impl Iterator<Item = [f32; 2]>) {
    let (before, after) = ring.split_at_mut(start % ring.len());
    for (slot, sample) in after.iter_mut().chain(before).zip(samples) {
        *slot = sample;
    }
}
