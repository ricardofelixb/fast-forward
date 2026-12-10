//! Note-only MIDI input and the lock-free callback boundary.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

mod ports;
pub(crate) use ports::Ports;
pub use ports::{MidiPortStatus, MidiStatus};

const PROJECT_STEP: u64 = 1 << 32;
const ROUTE_MASK: u64 = PROJECT_STEP - 1;

fn project_of(stamp: u64) -> u64 {
    stamp & !ROUTE_MASK
}

/// MIDI stamps combine the project requested by the session with the audio
/// callback's route epoch. The route's low bit is reserved for hum ownership.
#[derive(Debug, Default)]
pub(crate) struct MidiClock(AtomicU64);

impl MidiClock {
    pub(crate) fn stamp(&self) -> u64 {
        self.0.load(Relaxed)
    }

    pub(crate) fn open_project(&self) -> u64 {
        project_of(
            self.0
                .fetch_add(PROJECT_STEP, Relaxed)
                .wrapping_add(PROJECT_STEP),
        )
    }

    pub(crate) fn for_project(&self, project: u64) -> u64 {
        project | (self.stamp() & ROUTE_MASK)
    }

    pub(crate) fn advance_route(&self, step: u64, project: Option<u64>) {
        let _ = self.0.try_update(Relaxed, Relaxed, |stamp| {
            let current = project_of(stamp);
            // A change to the old instrument cannot invalidate the next project's notes.
            project
                .is_none_or(|project| project == current)
                .then(|| current | (stamp.wrapping_add(step) & ROUTE_MASK))
        });
    }
}

/// One source owns one ring. The session allocates the list nodes and reclaims
/// detached nodes so the audio callback never frees a ring or its storage.
#[derive(Debug)]
pub(crate) struct Source {
    pub(crate) next: Option<Box<Self>>,
    notes: Consumer<(u64, MidiNote)>,
    held: [bool; 128],
}

impl Source {
    const fn new(notes: Consumer<(u64, MidiNote)>) -> Self {
        Self {
            next: None,
            notes,
            held: [false; 128],
        }
    }

    pub(crate) fn clear(&mut self) {
        self.held.fill(false);
    }

    /// Returns true only after the source was abandoned and its keys released.
    pub(crate) fn drain(
        &mut self,
        held: &mut [usize; 128],
        epoch: u64,
        mut play: impl FnMut(MidiNote),
    ) -> bool {
        let mut apply = |note: MidiNote, keys: &mut [bool; 128]| {
            let i = usize::from(note.pitch);
            if note.velocity > 0 {
                held[i] += usize::from(!keys[i]);
                keys[i] = true;
                play(note);
            } else if keys[i] {
                keys[i] = false;
                held[i] -= 1;
                if held[i] == 0 {
                    play(note);
                }
            }
        };
        let disconnected = self.notes.is_abandoned();
        if disconnected {
            for pitch in 0..128 {
                apply(MidiNote { pitch, velocity: 0 }, &mut self.held);
            }
        } else {
            for _ in 0..self.notes.slots() {
                // A reset may be waiting behind another edit's return fence.
                if self
                    .notes
                    .peek()
                    .is_ok_and(|&(stamp, _)| project_of(stamp) > project_of(epoch))
                {
                    break;
                }
                if let Ok((stamp, note)) = self.notes.pop()
                    && stamp == epoch
                {
                    apply(note, &mut self.held);
                }
            }
        }
        disconnected
    }
}

/// A MIDI note on, or a note off when velocity is zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiNote {
    /// MIDI note number, 0 through 127.
    pub pitch: u8,
    /// Velocity, or zero to release the note.
    pub velocity: u8,
}

/// Reads a complete note message and merges all channels.
pub fn parse(bytes: &[u8]) -> Option<MidiNote> {
    let &[status, pitch @ 0..=127, velocity @ 0..=127] = bytes else {
        return None;
    };
    let velocity = match status & 0xf0 {
        0x80 => 0,
        0x90 => velocity,
        _ => return None,
    };
    Some(MidiNote { pitch, velocity })
}

/// Owns one MIDI producer. Only its callback writes to the ring.
#[derive(Debug)]
pub struct MidiRouter {
    notes: Route,
    dropped: Arc<AtomicU64>,
}

#[derive(Debug)]
enum Route {
    Direct(Producer<MidiNote>),
    Live(Producer<(u64, MidiNote)>, Arc<MidiClock>),
}

impl MidiRouter {
    /// Preallocates the ring and its dropped-event counter.
    pub fn new(capacity: usize) -> (Self, Consumer<MidiNote>) {
        let (notes, input) = RingBuffer::new(capacity);
        (
            Self {
                notes: Route::Direct(notes),
                dropped: Arc::default(),
            },
            input,
        )
    }

    pub(crate) fn live(dropped: Arc<AtomicU64>, clock: Arc<MidiClock>) -> (Self, Source) {
        let (notes, input) = RingBuffer::new(256);
        (
            Self {
                notes: Route::Live(notes, clock),
                dropped,
            },
            Source::new(input),
        )
    }

    /// Forwards only note messages. Never allocates, locks or does IO.
    pub fn handle(&mut self, bytes: &[u8]) {
        let Some(note) = parse(bytes) else { return };
        let dropped = match &mut self.notes {
            Route::Direct(notes) => notes.push(note).is_err(),
            Route::Live(notes, clock) => {
                let epoch = clock.stamp();
                epoch.is_multiple_of(2) && notes.push((epoch, note)).is_err()
            }
        };
        if dropped {
            self.dropped.fetch_add(1, Relaxed);
        }
    }

    /// Reads the number of note messages dropped since startup.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Relaxed)
    }
}
