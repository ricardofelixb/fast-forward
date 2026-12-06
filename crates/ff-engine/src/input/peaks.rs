use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering},
    },
};

use super::InputFailure;

/// The producer for a single capture stream. Only its data callback owns this.
#[derive(Debug)]
pub struct InputSamples {
    shared: Arc<Slots>,
    back: usize,
    scratch: Box<[f32]>,
}

pub(super) struct Reader {
    shared: Arc<Slots>,
    front: Cell<usize>,
}

#[derive(Debug)]
struct Slots {
    levels: [Box<[AtomicU32]>; 3],
    middle: AtomicUsize,
}

const NEW_BLOCK: usize = 4;

pub(super) fn channel(channels: u16) -> (InputSamples, Reader) {
    let channels = usize::from(channels);
    let shared = Arc::new(Slots {
        levels: std::array::from_fn(|_| (0..channels).map(|_| AtomicU32::new(0)).collect()),
        middle: AtomicUsize::new(1),
    });
    (
        InputSamples {
            shared: Arc::clone(&shared),
            back: 2,
            scratch: vec![0.0; channels].into_boxed_slice(),
        },
        Reader {
            shared,
            front: Cell::new(0),
        },
    )
}

impl InputSamples {
    /// Publishes an interleaved floating-point callback.
    pub fn f32(&mut self, samples: &[f32]) {
        self.publish(samples, |value| value);
    }

    /// Publishes an interleaved signed 16-bit callback.
    pub fn i16(&mut self, samples: &[i16]) {
        self.publish(samples, |value| f32::from(value) / 32768.0);
    }

    /// Publishes an interleaved unsigned 16-bit callback.
    pub fn u16(&mut self, samples: &[u16]) {
        self.publish(samples, |value| (f32::from(value) - 32768.0) / 32768.0);
    }

    fn publish<T: Copy>(&mut self, samples: &[T], amplitude: impl Fn(T) -> f32) {
        if samples.len() < self.scratch.len() {
            return;
        }
        self.scratch.fill(0.0);
        for frame in samples.chunks_exact(self.scratch.len()) {
            for (&value, peak) in frame.iter().zip(&mut self.scratch) {
                let value = amplitude(value);
                if value.is_finite() {
                    *peak = peak.max(value.abs());
                }
            }
        }
        for (peak, &value) in self.shared.levels[self.back].iter().zip(&self.scratch) {
            peak.store(value.to_bits(), Ordering::Relaxed);
        }
        // Producer and reader each own a private slot. Swapping with the middle
        // hands off a complete block, or replaces an unread block with a newer one.
        self.back = self
            .shared
            .middle
            .swap(self.back | NEW_BLOCK, Ordering::AcqRel)
            & !NEW_BLOCK;
    }
}

impl Reader {
    pub(super) fn has_block(&self) -> bool {
        self.shared.middle.load(Ordering::Acquire) & NEW_BLOCK != 0
    }

    pub(super) fn dbfs(&self) -> Vec<Option<f32>> {
        if self.has_block() {
            // Only this reader can clear NEW_BLOCK. The previous front slot cannot
            // be written by the producer until ownership is released by this swap.
            let next = self.shared.middle.swap(self.front.get(), Ordering::AcqRel);
            self.front.set(next & !NEW_BLOCK);
        }
        self.shared.levels[self.front.get()]
            .iter()
            .map(|peak| {
                let amplitude = f32::from_bits(peak.load(Ordering::Relaxed));
                (amplitude > 0.0).then(|| 20.0 * amplitude.log10())
            })
            .collect()
    }
}

/// Error signal for the same stream as an [`InputSamples`] producer.
#[derive(Clone, Debug, Default)]
pub struct InputErrors(Arc<AtomicU8>);

impl InputErrors {
    /// Signals a terminal stream error. An xrun is just a gap: the last complete
    /// block remains available and the stream keeps running.
    pub fn report(&self, failure: InputFailure) {
        let code = match failure {
            InputFailure::Xrun => return,
            InputFailure::DeviceChanged => 1,
            InputFailure::Disconnected => 2,
            InputFailure::Invalidated => 3,
            InputFailure::PermissionDenied => 4,
            _ => 5,
        };
        let _first = self
            .0
            .compare_exchange(0, code, Ordering::Release, Ordering::Relaxed);
    }

    pub(super) fn failure(&self) -> Option<InputFailure> {
        match self.0.load(Ordering::Acquire) {
            0 => None,
            1 => Some(InputFailure::DeviceChanged),
            2 => Some(InputFailure::Disconnected),
            3 => Some(InputFailure::Invalidated),
            4 => Some(InputFailure::PermissionDenied),
            _ => Some(InputFailure::Stream),
        }
    }
}
