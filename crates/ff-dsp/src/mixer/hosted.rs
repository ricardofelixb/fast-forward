use ff_clap::{BlockTime, NoteEdge, OfflineInstrument};
use ff_core::{CommandError, Cursor, Sounding, Track};

use super::frame_index;
use crate::{effects::Stereo, voice::note_id};

const GATES: usize = 128;
const EDGES: usize = 256;

#[derive(Debug)]
struct Gate {
    off: NoteEdge,
    note: u64,
    pass: u32,
    end: Option<f64>,
}

/// Live schedule and bounded scratch for one CLAP track. The processor caches
/// the same frames that the strip and detector passes are about to read.
#[derive(Debug)]
pub(crate) struct Hosted {
    processor: OfflineInstrument,
    active: Vec<Gate>,
    edges: Vec<NoteEdge>,
    start: usize,
    id: usize,
    failed: bool,
}

impl Hosted {
    pub(super) fn new(track: &Track, rate: u32) -> Result<Self, CommandError> {
        let id = track
            .clap_id()
            .expect("only CLAP tracks prepare a hosted source");
        let processor = ff_clap::prepare_live_instrument(id, rate, EDGES)
            .map_err(|err| crate::instrument::hosted::unavailable(track.id(), id, err))?;
        Ok(Self {
            processor,
            active: Vec::with_capacity(GATES),
            edges: Vec::with_capacity(EDGES),
            start: 0,
            id: 0,
            failed: false,
        })
    }

    pub(crate) fn sample(&self, frame: usize) -> Stereo {
        if self.failed {
            [0.0; 2]
        } else {
            self.processor.sample(frame - self.start)
        }
    }

    pub(super) fn stop(&mut self) {
        self.processor.stop();
    }

    pub(crate) fn release(&mut self) {
        self.retime(|_| None, |_| 0.0);
    }

    fn retime(&mut self, update: impl Fn(&Gate) -> Option<f64>, at: impl Fn(f64) -> f64) {
        for gate in &mut self.active {
            gate.end = gate.end.and_then(|_| update(gate));
            gate.off.frame = gate.end.map_or(0, |end| frame_index(at(end)));
        }
    }

    pub(super) fn tempo(&mut self, at: impl Fn(f64) -> f64) {
        self.retime(|gate| gate.end, at);
    }

    pub(super) fn edit(&mut self, track: &Track, frame: usize, at: impl Fn(f64) -> f64) {
        self.retime(
            |gate| {
                let note = track.sounding_note_number(gate.note, gate.pass)?;
                (note.note.pitch().midi() == gate.off.key
                    && frame_index(at(note.start.beats())) <= frame)
                    .then(|| note.end.beats())
            },
            &at,
        );
    }

    pub(super) fn refill(
        &mut self,
        track: &Track,
        next: &mut Cursor,
        range: std::ops::Range<usize>,
        time_at: &impl Fn(usize) -> BlockTime,
        at: &impl Fn(f64) -> f64,
    ) -> u64 {
        self.start = range.start;
        let mut start = range.start;
        let mut overloads = 0;
        while !self.failed && start < range.end {
            let time = time_at(start);
            self.edges.clear();
            let mut end = start;
            while end < range.end && self.collect(track, next, end, time.playing, at) {
                end += 1;
            }
            let reset = end == start;
            if reset {
                // An indivisible sample exceeded capacity. Clear every held
                // gate together and resume at the first unconsumed sample.
                self.active.clear();
                *next = track.seek(|beat| frame_index(at(beat.beats())) <= start);
                overloads += 1;
                end += 1;
            }
            if self
                .processor
                .process_live(time, start - self.start, end - start, &self.edges, reset)
                .is_err()
            {
                self.failed = true;
                self.stop();
            }
            start = end;
        }
        overloads
    }

    // Check a whole sample before committing its cursor or any gate changes.
    fn collect(
        &mut self,
        track: &Track,
        next: &mut Cursor,
        frame: usize,
        playing: bool,
        at: &impl Fn(f64) -> f64,
    ) -> bool {
        let offs = self
            .active
            .iter()
            .filter(|gate| gate.off.frame <= frame)
            .count();
        let remaining = EDGES - self.edges.len();
        if offs > remaining {
            return false;
        }
        let mut room = (remaining - offs).min(GATES - self.active.len() + offs);
        let due = |cursor| {
            track
                .sounding(cursor)
                .filter(|note| playing && frame_index(at(note.start.beats())) <= frame)
        };
        let end = |note: Sounding<'_>| frame_index(at(note.end.beats()));
        let mut checked = *next;
        while let Some(note) = due(checked) {
            if end(note) > frame && !self.held(note_id(note.note), note.pass, frame) {
                let Some(left) = room.checked_sub(1) else {
                    return false;
                };
                room = left;
            }
            checked = track.after(checked);
        }
        self.active.retain(|gate| {
            if gate.off.frame > frame {
                return true;
            }
            self.edges.push(NoteEdge { frame, ..gate.off });
            false
        });
        // An edit can move a sounding note to this exact frame. Keep its gate
        // rather than starting it again if the new schedule still holds it.
        while let Some(note) = due(*next) {
            *next = track.after(*next);
            let end_frame = end(note);
            if end_frame <= frame {
                continue;
            }
            let id = note_id(note.note);
            if self.held(id, note.pass, frame) {
                continue;
            }
            let edge = NoteEdge {
                frame,
                id: self.id,
                key: note.note.pitch().midi(),
                velocity: Some(note.note.vel()),
            };
            self.id = (self.id + 1) & 0x7fff_ffff;
            self.edges.push(edge);
            self.active.push(Gate {
                off: NoteEdge {
                    frame: end_frame,
                    velocity: None,
                    ..edge
                },
                note: id,
                pass: note.pass,
                end: Some(note.end.beats()),
            });
        }
        true
    }

    fn held(&self, id: u64, pass: u32, frame: usize) -> bool {
        self.active
            .iter()
            .any(|gate| gate.off.frame > frame && gate.note == id && gate.pass == pass)
    }
}
