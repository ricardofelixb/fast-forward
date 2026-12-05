//! Note-only MIDI input and the lock-free callback boundary.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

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
    notes: Producer<MidiNote>,
    dropped: Arc<AtomicU64>,
}

impl MidiRouter {
    /// Preallocates the ring and its dropped-event counter.
    pub fn new(capacity: usize) -> (Self, Consumer<MidiNote>) {
        Self::with_counter(capacity, Arc::default())
    }

    pub(crate) fn with_counter(
        capacity: usize,
        dropped: Arc<AtomicU64>,
    ) -> (Self, Consumer<MidiNote>) {
        let (notes, input) = RingBuffer::new(capacity);
        (Self { notes, dropped }, input)
    }

    /// Forwards only note messages. Never allocates, locks or does IO.
    pub fn handle(&mut self, bytes: &[u8]) {
        if let Some(note) = parse(bytes)
            && self.notes.push(note).is_err()
        {
            self.dropped.fetch_add(1, Relaxed);
        }
    }

    /// Reads the number of note messages dropped since startup.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Relaxed)
    }
}
