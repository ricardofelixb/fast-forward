//! Worker-to-output delivery. Capture callbacks can stamp blocks but never run the detector.

use std::sync::{
    Arc,
    atomic::{
        AtomicBool, AtomicU8, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};

use ff_dsp::{HumAnalysis, HumNoteStream, HumSpan};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::{input::InputValidity, midi::MidiNote};

const EDGES: usize = 32;
static NEXT_ATTACHMENT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default)]
pub(super) struct Fence {
    attachment: u64,
    closed: AtomicBool,
    route: AtomicU64,
    acknowledged: AtomicU64,
    transport: AtomicU64,
    dropped: AtomicU64,
    held: AtomicU8,
}

impl Fence {
    pub(super) fn close(&self) {
        self.closed.store(true, Release);
    }

    pub(super) fn closed(&self) -> bool {
        self.closed.load(Acquire)
    }

    fn stamp(&self) -> Option<HumStamp> {
        let route = self.route.load(Acquire);
        let transport = self.transport.load(Acquire);
        (!self.closed() && transport != 0 && route == self.acknowledged.load(Acquire)).then_some(
            HumStamp {
                attachment: self.attachment,
                route,
                transport,
            },
        )
    }
}

/// An evidence token captured before publishing a block of input samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumStamp {
    attachment: u64,
    route: u64,
    transport: u64,
}

/// Shared with the input callback to fence queued samples across output boundaries.
#[derive(Clone, Debug)]
pub struct HumClock(Arc<Fence>);

impl HumClock {
    /// Stamps a fresh capture block, or returns `None` while the output resets or is detached.
    pub fn stamp(&self) -> Option<HumStamp> {
        self.0.stamp()
    }
}

/// The off-callback worker end of one hum attachment. Dropping it signals source loss.
#[derive(Debug)]
pub struct HumWorker {
    fence: Arc<Fence>,
    send: Producer<Edge>,
    detector: HumNoteStream,
    previous: Option<(HumStamp, u64, u32, u64)>,
}

impl HumWorker {
    /// Clones the clock to hand to the capture producer before starting callbacks.
    pub fn clock(&self) -> HumClock {
        HumClock(Arc::clone(&self.fence))
    }

    /// Discards the detector's evidence and releases the output's held note at its next boundary.
    pub fn discontinuity(&mut self) {
        self.previous = None;
        self.detector.reset();
        self.fence.route.fetch_add(1, Release);
    }

    /// Processes a block on the worker, discarding evidence from before an output reset.
    pub fn push(&mut self, stamp: HumStamp, span: HumSpan<'_>) {
        if self.fence.stamp() != Some(stamp) {
            return;
        }
        if self.previous.is_none_or(|(epoch, ..)| epoch != stamp) {
            self.detector.reset();
            self.previous = None;
        }
        let end = span.first_frame.checked_add(span.samples.len() as u64);
        if span.discontinuity
            || end.is_none()
            || self.previous.is_some_and(|(_, generation, rate, next)| {
                generation != span.generation || rate != span.rate || next != span.first_frame
            })
        {
            self.discontinuity();
            return;
        }
        self.previous = end.map(|next| (stamp, span.generation, span.rate, next));
        let mut overflow = false;
        self.detector.push(span, |edge| {
            if !overflow {
                let note = MidiNote {
                    pitch: edge.pitch,
                    velocity: edge.velocity,
                };
                overflow = self
                    .send
                    .push(Edge {
                        stamp,
                        generation: span.generation,
                        note,
                    })
                    .is_err();
                if overflow {
                    self.fence.dropped.fetch_add(1, Relaxed);
                    // Do not wait for this span to finish analysis to signal the release.
                    self.fence.route.fetch_add(1, Release);
                }
            }
        });
    }

    pub(crate) fn analysis(&self) -> Option<HumAnalysis> {
        let (stamp, ..) = self.previous?;
        if self.fence.stamp() != Some(stamp) {
            return None;
        }
        self.detector.analysis()
    }

    pub(crate) fn held_pitch(&self) -> Option<u8> {
        self.fence.held.load(Acquire).checked_sub(1)
    }

    /// Counts edge-ring overflow and attacks refused by the recorder.
    pub fn dropped(&self) -> u64 {
        self.fence.dropped.load(Relaxed)
    }
}

impl Drop for HumWorker {
    fn drop(&mut self) {
        self.fence.close();
    }
}

#[derive(Debug)]
pub(super) struct Edge {
    stamp: HumStamp,
    pub(super) generation: u64,
    pub(super) note: MidiNote,
}

#[derive(Debug)]
pub(super) struct HumOutput {
    pub(super) fence: Arc<Fence>,
    receive: Consumer<Edge>,
    validity: Option<InputValidity>,
    pub(super) held: Option<(u8, u64)>,
}

impl HumOutput {
    pub(super) fn channel(validity: Option<InputValidity>) -> (Box<Self>, HumWorker) {
        let fence = Arc::new(Fence {
            attachment: NEXT_ATTACHMENT.fetch_add(1, Relaxed),
            ..Fence::default()
        });
        let (send, receive) = RingBuffer::new(EDGES);
        (
            Box::new(Self {
                fence: Arc::clone(&fence),
                receive,
                validity,
                held: None,
            }),
            HumWorker {
                fence,
                send,
                detector: HumNoteStream::default(),
                previous: None,
            },
        )
    }

    pub(super) fn reset(&self) {
        self.fence.transport.fetch_add(1, AcqRel);
    }

    pub(super) fn refuse(&self) {
        self.fence.dropped.fetch_add(1, Relaxed);
        self.reset();
    }

    pub(super) fn pending_route(&self) -> Option<u64> {
        let route = self.fence.route.load(Acquire);
        (route != self.fence.acknowledged.load(Relaxed)).then_some(route)
    }

    pub(super) fn acknowledge(&self, route: u64) {
        self.fence.acknowledged.store(route, Release);
    }

    pub(super) fn queued(&self) -> usize {
        self.receive.slots().min(EDGES)
    }

    pub(super) fn current(&self, generation: u64) -> bool {
        self.validity
            .as_ref()
            .is_none_or(|validity| validity.is_current(generation))
    }

    pub(super) fn set_held(&mut self, held: Option<(u8, u64)>) {
        self.held = held;
        self.fence
            .held
            .store(held.map_or(0, |(pitch, _)| pitch + 1), Release);
    }

    pub(super) fn pop(&mut self) -> Option<Edge> {
        let edge = self.receive.pop().ok()?;
        (self.fence.stamp() == Some(edge.stamp)).then_some(edge)
    }
}
