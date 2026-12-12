//! The audio thread closes notes and keeps a bounded preview until the edit arrives.

use std::ops::Range;

use ff_core::{Command, CommandError, Document, Ticks, TrackKey};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::{midi::MidiNote, transport::Clock};

const CAPACITY: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Recorded {
    pub(crate) pitch: u8,
    pub(crate) velocity: u8,
    start: Ticks,
    length: Ticks,
}

impl Recorded {
    pub(crate) fn end(self) -> f64 {
        self.start.beats() + self.length.beats()
    }

    fn command(self, track: &str) -> Command {
        Command::NoteAdd {
            track: track.into(),
            pitch: self
                .pitch
                .to_string()
                .parse()
                .expect("a MIDI note has a valid pitch"),
            start: self.start,
            length: self.length,
            vel: self.velocity,
        }
    }
}

#[derive(Debug)]
enum Event {
    Note(Recorded),
    Boundary { first: u64, end: bool },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Preview {
    pub(crate) serial: u64,
    pub(crate) track: TrackKey,
    pub(crate) note: Recorded,
}

#[derive(Debug)]
pub(crate) struct Capture {
    send: Producer<Event>,
    pub(crate) active: bool,
    floor: Option<f64>,
    keys: [Option<(Ticks, u8)>; 128],
    held: usize,
    pass: Vec<(u64, Recorded)>,
    first: u64,
    serial: u64,
    previews: Vec<Preview>,
    next: usize,
}

pub(crate) fn channel() -> (Capture, Recorder) {
    let (send, receive) = RingBuffer::new(CAPACITY);
    (
        Capture {
            send,
            active: false,
            floor: None,
            keys: [None; 128],
            held: 0,
            pass: Vec::with_capacity(CAPACITY),
            first: 0,
            serial: 0,
            previews: Vec::with_capacity(CAPACITY),
            next: 0,
        },
        Recorder {
            receive,
            take: None,
        },
    )
}

impl Capture {
    pub(crate) fn begin(&mut self, floor: Option<f64>) {
        self.active = true;
        self.floor = floor;
    }

    /// Returns false only if backpressure prevents recording a note-on.
    pub(crate) fn note(&mut self, note: MidiNote, beat: f64) -> bool {
        if !self.active {
            return true;
        }
        let Ok(beat) = Ticks::try_from(self.floor.map_or(beat, |floor| beat.max(floor))) else {
            return true;
        };
        self.release(note.pitch, beat);
        if note.velocity > 0 {
            // Each held key reserves one note and both boundary markers.
            if self.send.slots() <= self.held + 2 {
                return false;
            }
            self.keys[usize::from(note.pitch)] = Some((beat, note.velocity));
            self.held += 1;
        }
        true
    }

    fn release(&mut self, pitch: u8, end: Ticks) {
        let Some((start, velocity)) = self.keys[usize::from(pitch)].take() else {
            return;
        };
        self.held -= 1;
        let length = Ticks::try_from((end.beats() - start.beats()).max(Ticks::ONE.beats()))
            .expect("the difference of positive positions fits in ticks");
        let note = Recorded {
            pitch,
            velocity,
            start,
            length,
        };
        self.send
            .push(Event::Note(note))
            .expect("a held key reserves a note slot");
        // The project gets the whole pass even if the immediate playback cache fills.
        if self.previews.len() + self.pass.len() < CAPACITY {
            self.pass.push((self.serial, note));
        }
        self.serial += 1;
    }

    pub(crate) fn close_keys(&mut self, beat: f64) {
        let end_tick = Ticks::try_from(beat).ok();
        for pitch in 0..128 {
            if let Some((start, _)) = self.keys[usize::from(pitch)] {
                self.release(pitch, end_tick.unwrap_or(start));
            }
        }
    }

    fn boundary(&mut self, beat: f64, end: bool) {
        self.close_keys(beat);
        if end || self.serial != self.first {
            self.send
                .push(Event::Boundary {
                    first: self.first,
                    end,
                })
                .expect("each note leaves room for the wrap and the take end");
        }
    }

    pub(crate) fn wrap(&mut self, beat: f64, track: Option<TrackKey>) {
        if self.active {
            self.boundary(beat, false);
            self.floor = None;
            if !self.pass.is_empty() {
                let track = track.expect("a recording has an armed track");
                self.previews
                    .extend(self.pass.iter().map(|&(serial, note)| Preview {
                        serial,
                        track,
                        note,
                    }));
                self.previews
                    .sort_unstable_by_key(|preview| (preview.note.start, preview.serial));
            }
            self.clear_pass();
        }
    }

    pub(crate) fn end(&mut self, beat: f64) {
        // Even a canceled count-in must release the owner's empty take.
        self.boundary(beat, true);
        self.clear_pass();
        self.active = false;
    }

    fn clear_pass(&mut self) {
        self.first = self.serial;
        self.pass.clear();
    }

    pub(crate) fn discard_previews(&mut self) {
        self.previews.clear();
        self.next = 0;
    }

    pub(crate) fn replace_track(
        &mut self,
        track: TrackKey,
        armed: bool,
        clock: Clock,
        frame: usize,
        beat: f64,
    ) {
        if armed {
            self.close_keys(beat);
            self.pass.clear();
        }
        self.previews.retain(|preview| preview.track != track);
        self.position(clock, frame);
    }

    pub(crate) fn acknowledge(&mut self, serials: &Range<u64>, clock: Clock, frame: usize) {
        self.previews.retain(|note| !serials.contains(&note.serial));
        self.position(clock, frame);
    }

    pub(crate) fn position(&mut self, clock: Clock, frame: usize) {
        self.next = self
            .previews
            .partition_point(|preview| clock.frame_at(preview.note.start.beats()) < frame as f64);
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clock positions are rounded whole frames"
    )]
    pub(crate) fn preview_span(&self, clock: Clock, frame: usize, len: usize) -> usize {
        self.previews.get(self.next).map_or(len, |preview| {
            len.min((clock.frame_at(preview.note.start.beats()) - frame as f64).max(1.0) as usize)
        })
    }

    pub(crate) fn due(&mut self, clock: Clock, frame: usize) -> Option<Preview> {
        let preview = *self.previews.get(self.next)?;
        if clock.frame_at(preview.note.start.beats()) > frame as f64 {
            return None;
        }
        self.next += 1;
        Some(preview)
    }
}

#[derive(Debug)]
pub(crate) struct Recorder {
    receive: Consumer<Event>,
    pub(crate) take: Option<Take>,
}

#[derive(Debug)]
pub(crate) struct Pass {
    pub(crate) serials: Range<u64>,
    pub(crate) track: TrackKey,
    notes: Vec<Recorded>,
}

impl Pass {
    pub(crate) fn commit(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let track = document.project().track_by_key(self.track).ok_or_else(|| {
            CommandError::new(
                "unknown_track",
                "The recorded track no longer exists.",
                "Pass an existing track ID, or add a track first.",
            )
        })?;
        let commands: Vec<_> = self
            .notes
            .drain(..)
            .map(|note| note.command(track.id()))
            .collect();
        document.execute_batch(commands)?;
        Ok(())
    }
}

impl Recorder {
    pub(crate) fn next_pass(&mut self) -> Option<Pass> {
        while let Ok(event) = self.receive.pop() {
            let Some(take) = &mut self.take else { continue };
            match event {
                Event::Note(note) => take.notes.push(note),
                Event::Boundary { first, end } => {
                    let notes = std::mem::take(&mut take.notes);
                    let track = take.track;
                    if end {
                        self.take = None;
                    }
                    if !notes.is_empty() {
                        return Some(Pass {
                            serials: first..first + notes.len() as u64,
                            track,
                            notes,
                        });
                    }
                }
            }
        }
        None
    }
}

#[derive(Debug)]
pub(crate) struct Take {
    track: TrackKey,
    notes: Vec<Recorded>,
}

impl Take {
    pub(crate) const fn new(track: TrackKey) -> Self {
        Self {
            track,
            notes: Vec::new(),
        }
    }
}
