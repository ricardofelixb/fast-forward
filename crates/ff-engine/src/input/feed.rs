//! The callback owns one ring producer for the life of its stream. The session and
//! worker share the consumer, so only they can move or retire it on a stream change.

use std::{
    num::NonZeroU16,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{
            AtomicU8, AtomicU64,
            Ordering::{AcqRel, Acquire, Relaxed, Release},
        },
    },
    time::Instant,
};

use ff_core::TrackKey;
use rtrb::{Consumer, Producer, RingBuffer};

use super::{InputFailure, InputState};

const CAPACITY: usize = 8192;
const EPOCH: u64 = 1 << u16::BITS;

/// The reason an explicit reader can or cannot receive input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputRouteState {
    /// The track, device and channel resolve.
    Active,
    /// No device is selected.
    DeviceOff,
    /// The selected stream could not be opened or was lost.
    DeviceUnavailable(InputFailure),
    /// The requested track does not exist in the current project.
    TrackMissing,
    /// The track has no channel assignment.
    ChannelOff,
    /// The active stream does not have the requested channel.
    ChannelUnavailable,
}

/// Control snapshot for one reader. Unavailable routes have no usable samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRoute {
    /// Requested project track ID.
    pub track: String,
    /// Explicitly selected device, if any.
    pub device_id: Option<String>,
    /// Assigned 1-based channel, if any.
    pub channel: Option<NonZeroU16>,
    /// Actual stream rate, if available.
    pub sample_rate_hz: Option<u32>,
    /// Current route or the reason it cannot capture.
    pub state: InputRouteState,
    /// Session-local route and continuity identity.
    pub generation: u64,
    /// Total discarded input frames of known length in this session.
    pub dropped_frames: u64,
    /// Total xruns of unknown length in this session.
    pub xruns: u64,
}

/// A consecutive mono span copied into the caller's buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSpan {
    /// Match this with the control snapshot before interpreting or dispatching the evidence.
    pub generation: u64,
    /// First input frame, relative to this generation.
    pub first_frame: u64,
    /// Number of valid samples at the start of the buffer.
    pub frames: usize,
    /// Monotonic instant at the start of the input callback.
    pub callback_at: Instant,
    /// Number of frames delivered by the callback, including any dropped tail.
    pub callback_frames: usize,
    /// Offset of the first valid sample within that callback.
    pub callback_offset: usize,
    /// This is the first span of a generation or the first after a known gap.
    pub discontinuity: bool,
}

/// The sole in-process reader for a session. Drop it off the audio callback.
#[derive(Debug)]
pub struct InputReader {
    feed: Feed,
    released: bool,
    next: Option<(u64, u64)>,
    not_before: u64,
    skipped: u64,
}

pub(crate) enum RecentInput {
    Span(InputSpan),
    Discarded(usize),
}

/// A handle to one stream's atomic validity signal. It never locks the feed.
#[derive(Debug)]
pub(crate) struct InputValidity(InputErrors);

impl InputValidity {
    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.0
            .active()
            .is_some_and(|(current, _)| current == generation)
    }
}

impl InputReader {
    /// Gets route and diagnostics together. This is a control operation, not a realtime call.
    pub fn snapshot(&self) -> Option<InputRoute> {
        if self.released {
            return None;
        }
        let shared = self.feed.lock();
        let mut route = shared.route.clone()?;
        let (counts, failure) = shared.observe();
        route.generation = counts.generation;
        route.dropped_frames = counts.dropped_frames;
        route.xruns = counts.xruns;
        if let Some(failure) = failure {
            route.state = InputRouteState::DeviceUnavailable(failure);
            route.sample_rate_hz = None;
        }
        Some(route)
    }

    /// Copies one span without waiting or allocating. `None` leaves no valid output.
    /// Control contention, empty buffers and unavailable routes all return `None`.
    pub fn try_read(&mut self, out: &mut [f32]) -> Option<InputSpan> {
        match self.try_read_recent(out, u64::MAX)? {
            RecentInput::Span(span) => Some(span),
            RecentInput::Discarded(_) => None,
        }
    }

    pub(crate) fn try_read_recent(&mut self, out: &mut [f32], max_age: u64) -> Option<RecentInput> {
        if self.released || out.is_empty() {
            return None;
        }
        let mut shared = self.feed.0.try_lock().ok()?;
        let stream = shared.stream.as_mut()?;
        let generation = stream.errors.active()?.0;
        let (first, frames) =
            match stream.copy(generation, self.not_before, max_age, out, &mut self.skipped)? {
                Copied::Span(first, frames) => (first, frames),
                Copied::Backlog(frames) => {
                    self.next = None;
                    return Some(RecentInput::Discarded(frames));
                }
            };
        let span = InputSpan {
            generation,
            first_frame: first.index,
            frames,
            callback_at: first.callback_at,
            callback_frames: first.callback_frames,
            callback_offset: first.callback_offset,
            discontinuity: self.next != Some((generation, first.index)),
        };
        if stream
            .errors
            .active()
            .is_none_or(|(current, _)| current != generation)
        {
            self.skipped += frames as u64;
            out[..frames].fill(0.0);
            return None;
        }
        self.next = Some((generation, span.first_frame + span.frames as u64));
        Some(RecentInput::Span(span))
    }

    pub(crate) fn discard_pending(&mut self) -> usize {
        let mut shared = self.feed.lock();
        let Some(stream) = shared.stream.as_mut() else {
            return 0;
        };
        // Fence an in-flight callback as well as the frames already in the ring.
        self.not_before = stream.errors.0.position.load(Acquire);
        self.next = None;
        stream.discard()
    }

    pub(crate) fn skipped_frames(&self) -> u64 {
        self.skipped
    }

    pub(crate) fn validity(&self) -> Option<InputValidity> {
        let shared = self.feed.lock();
        Some(InputValidity(shared.stream.as_ref()?.errors.clone()))
    }

    /// Rechecks evidence before dispatch. Returns false on control contention or route loss.
    pub fn is_current(&self, generation: u64) -> bool {
        !self.released
            && self
                .feed
                .0
                .try_lock()
                .ok()
                .and_then(|shared| shared.stream.as_ref()?.errors.active())
                .is_some_and(|(current, _)| current == generation)
    }

    /// Stops publication and returns the slot without closing the selected device.
    /// This control operation may wait for an in-progress route change.
    pub fn release(&mut self) {
        if !self.released {
            let mut shared = self.feed.lock();
            // Retain the route strings until a control-side replacement or teardown.
            shared.attached = false;
            shared.set_channel(None);
            self.released = true;
        }
    }
}

impl Drop for InputReader {
    fn drop(&mut self) {
        self.release();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Diagnostics {
    pub(super) generation: u64,
    pub(super) dropped_frames: u64,
    pub(super) xruns: u64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Feed(Arc<Mutex<ReadSide>>);

#[derive(Debug, Default)]
pub(super) struct ReadSide {
    pub(super) route: Option<InputRoute>,
    pub(super) track: Option<TrackKey>,
    pub(super) direct_channel: Option<NonZeroU16>,
    pub(super) attached: bool,
    stream: Option<Receiver>,
    previous: Diagnostics,
}

impl Feed {
    pub(super) fn lock(&self) -> MutexGuard<'_, ReadSide> {
        self.0.lock().expect("input feed lock holds no user code")
    }

    pub(super) fn reader(&self) -> InputReader {
        InputReader {
            feed: self.clone(),
            released: false,
            next: None,
            not_before: 0,
            skipped: 0,
        }
    }
}

impl ReadSide {
    pub(super) fn set_route(&mut self, route: InputRoute) {
        self.set_channel(if route.state == InputRouteState::Active {
            route.channel
        } else {
            None
        });
        self.route = Some(route);
    }

    pub(super) fn diagnostics(&self) -> Diagnostics {
        self.observe().0
    }

    fn observe(&self) -> (Diagnostics, Option<InputFailure>) {
        let Some(stream) = &self.stream else {
            return (self.previous, None);
        };
        let signals = &stream.errors.0;
        let failure = stream.errors.failure();
        let counts = Diagnostics {
            generation: signals.route.load(Acquire) / EPOCH + u64::from(failure.is_some()),
            dropped_frames: self.previous.dropped_frames + signals.dropped.load(Relaxed),
            xruns: self.previous.xruns + signals.xruns.load(Acquire),
        };
        (counts, failure)
    }

    pub(super) fn set_channel(&mut self, channel: Option<NonZeroU16>) {
        if let Some(stream) = &mut self.stream {
            stream.set_channel(channel);
        } else {
            self.previous.generation += 1;
        }
    }

    pub(super) fn remove_stream(&mut self) {
        self.previous = self.diagnostics();
        if let Some(mut stream) = self.stream.take() {
            stream.discard();
        }
    }

    pub(super) fn install(&mut self, stream: Receiver) {
        stream
            .errors
            .0
            .route
            .fetch_add(self.previous.generation * EPOCH, AcqRel);
        self.stream = Some(stream);
    }
}

#[derive(Debug)]
pub(super) struct Receiver {
    read: Consumer<Frame>,
    errors: InputErrors,
}

enum Copied {
    Span(Frame, usize),
    Backlog(usize),
}

impl Receiver {
    fn copy(
        &mut self,
        generation: u64,
        not_before: u64,
        max_age: u64,
        out: &mut [f32],
        skipped: &mut u64,
    ) -> Option<Copied> {
        let mut chunk = self.read.read_chunk(self.read.slots()).ok()?;
        let (head, tail) = chunk.as_mut_slices();
        let total = head.len() + tail.len();
        let mut queued = head.iter_mut().chain(tail).peekable();
        let mut stale = 0;
        while let Some(frame) =
            queued.next_if(|frame| frame.generation < generation || frame.position < not_before)
        {
            frame.value = 0.0;
            stale += 1;
        }
        *skipped += stale as u64;
        let Some(first) = queued
            .peek()
            .filter(|frame| frame.generation == generation)
            .map(|frame| **frame)
        else {
            chunk.commit(stale);
            return None;
        };
        if self
            .errors
            .0
            .position
            .load(Acquire)
            .saturating_sub(first.position)
            > max_age
        {
            for frame in queued {
                frame.value = 0.0;
            }
            chunk.commit_all();
            return Some(Copied::Backlog(total - stale));
        }
        let mut frames = 0;
        for (output, frame) in out.iter_mut().zip(queued) {
            if frame.generation != generation
                || frame.index != first.index + frames as u64
                || frame.callback_offset != first.callback_offset + frames
            {
                break;
            }
            *output = std::mem::take(&mut frame.value);
            frames += 1;
        }
        // Do not consume the first frame of the next span, even if it is from an xrun.
        chunk.commit(stale + frames);
        Some(Copied::Span(first, frames))
    }

    fn discard(&mut self) -> usize {
        let slots = self.read.slots();
        if let Ok(mut chunk) = self.read.read_chunk(slots) {
            let (head, tail) = chunk.as_mut_slices();
            for frame in head.iter_mut().chain(tail) {
                frame.value = 0.0;
            }
            chunk.commit_all();
            slots
        } else {
            0
        }
    }

    fn set_channel(&mut self, channel: Option<NonZeroU16>) {
        // Discard queued old data before enabling the new route. An in-flight callback
        // may still publish old frames; the reader compares their generation as well.
        self.discard();
        let channel = channel.map_or(0, NonZeroU16::get);
        self.errors.0.route.update(AcqRel, Acquire, |word| {
            (word & !(EPOCH - 1)) + EPOCH + u64::from(channel)
        });
    }
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    generation: u64,
    index: u64,
    position: u64,
    callback_at: Instant,
    callback_frames: usize,
    callback_offset: usize,
    value: f32,
}

#[derive(Debug)]
pub(super) struct Writer {
    send: Producer<Frame>,
    errors: InputErrors,
    generation: u64,
    index: u64,
}

pub(super) fn stream() -> (Writer, Receiver, InputErrors) {
    let (send, read) = RingBuffer::new(CAPACITY);
    let errors = InputErrors::default();
    (
        Writer {
            send,
            errors: errors.clone(),
            generation: 0,
            index: 0,
        },
        Receiver {
            read,
            errors: errors.clone(),
        },
        errors,
    )
}

impl Writer {
    pub(super) fn publish<T: Copy>(
        &mut self,
        samples: &[T],
        channels: usize,
        callback_at: Instant,
        amplitude: impl Fn(T) -> f32,
    ) {
        let Some((generation, selected)) = self.errors.active() else {
            return;
        };
        if self.generation != generation {
            self.generation = generation;
            self.index = 0;
        }
        let frames = samples.len() / channels;
        let prefix = frames.min(self.send.slots());
        let first = self.index;
        let position = self.errors.0.position.fetch_add(frames as u64, Release);
        let written = self.send.write_chunk_uninit(prefix).map_or(0, |chunk| {
            chunk.fill_from_iter(samples.chunks_exact(channels).take(prefix).enumerate().map(
                |(i, frame)| {
                    let value = amplitude(frame[selected]);
                    Frame {
                        generation,
                        index: first + i as u64,
                        position: position + i as u64,
                        callback_at,
                        callback_frames: frames,
                        callback_offset: i,
                        value: if value.is_finite() { value } else { 0.0 },
                    }
                },
            ))
        });
        self.index += frames as u64;
        if written < frames {
            self.errors
                .0
                .dropped
                .fetch_add((frames - written) as u64, Relaxed);
        }
    }
}

/// Error signal for one stream, never reused when the same device ID is selected again.
#[derive(Clone, Debug, Default)]
pub struct InputErrors(Arc<Signals>);

#[derive(Debug, Default)]
struct Signals {
    // Channel in the low 16 bits, generation above it. Xruns advance the generation
    // without waiting for either the session or another data callback.
    route: AtomicU64,
    failure: AtomicU8,
    dropped: AtomicU64,
    xruns: AtomicU64,
    // Whole-stream cursor including dropped tails, published before the ring commit.
    position: AtomicU64,
}

impl InputErrors {
    /// Invalidates old evidence even if no data callback follows. Xruns keep the stream running.
    pub fn report(&self, failure: InputFailure) {
        let code = match failure {
            InputFailure::Xrun => {
                self.0.route.fetch_add(EPOCH, AcqRel);
                self.0.xruns.fetch_add(1, Release);
                return;
            }
            InputFailure::DeviceChanged => 1,
            InputFailure::Disconnected => 2,
            InputFailure::Invalidated => 3,
            InputFailure::PermissionDenied => 4,
            _ => 5,
        };
        let _first = self.0.failure.compare_exchange(0, code, Release, Relaxed);
    }

    fn active(&self) -> Option<(u64, usize)> {
        let word = self.0.route.load(Acquire);
        let channel = usize::try_from(word & (EPOCH - 1)).ok()?;
        (self.failure().is_none()).then_some((word / EPOCH, channel.checked_sub(1)?))
    }

    pub(super) fn failure(&self) -> Option<InputFailure> {
        match self.0.failure.load(Acquire) {
            0 => None,
            1 => Some(InputFailure::DeviceChanged),
            2 => Some(InputFailure::Disconnected),
            3 => Some(InputFailure::Invalidated),
            4 => Some(InputFailure::PermissionDenied),
            _ => Some(InputFailure::Stream),
        }
    }
}

#[cfg(test)]
mod tests;

pub(super) fn device_state(state: InputState, reason: Option<InputFailure>) -> InputRouteState {
    match (state, reason) {
        (InputState::Active, _) => InputRouteState::Active,
        (_, Some(reason)) => InputRouteState::DeviceUnavailable(reason),
        _ => InputRouteState::DeviceOff,
    }
}
