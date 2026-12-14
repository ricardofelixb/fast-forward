use std::{ops::Range, sync::Arc};

use ff_clap::{BlockTime, NoteEdge, OfflineInstrument};
use ff_core::{CommandError, Cursor, Sounding, Track};

use super::frame_index;
use crate::{
    automation::{AutomationFrame, ParamSchedule, song_block_end},
    effects::Stereo,
    voice::{Origin, note_id},
};

const GATES: usize = 128;
const EDGES: usize = 256;

#[derive(Debug)]
struct Gate {
    off: NoteEdge,
    origin: Origin,
    end: Option<f64>,
}

/// Live schedule and bounded scratch for one CLAP track. The processor caches
/// the same frames that the strip and detector passes are about to read.
#[derive(Debug)]
pub(crate) struct Hosted {
    processor: OfflineInstrument,
    active: Vec<Gate>,
    pending: Vec<(Gate, u8)>,
    edges: Vec<NoteEdge>,
    pub(super) params: ParamSchedule,
    state_loads: u64,
    keys: Option<[u8; 128]>,
    start: usize,
    id: usize,
    failed: bool,
}

impl Hosted {
    pub(super) fn new(
        track: &str,
        id: &str,
        rate: u32,
        state: Option<Arc<[u8]>>,
    ) -> Result<Self, CommandError> {
        let processor = ff_clap::prepare_live_instrument(id, rate, EDGES, state)
            .map_err(|err| crate::instrument::hosted::unavailable(track, id, err))?;
        Ok(Self {
            keys: processor.uses_midi1().then_some([0; 128]),
            processor,
            active: Vec::with_capacity(GATES),
            pending: Vec::with_capacity(GATES),
            edges: Vec::with_capacity(EDGES),
            params: ParamSchedule::new(None),
            state_loads: 0,
            start: 0,
            id: 0,
            failed: false,
        })
    }

    pub(super) fn state_handle(&self) -> ff_clap::StateHandle {
        self.processor.state_handle()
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

    fn clear_gates(&mut self) {
        self.active.clear();
        self.pending.clear();
        if let Some(keys) = &mut self.keys {
            keys.fill(0);
        }
    }

    pub(crate) fn trigger(
        &mut self,
        key: u8,
        velocity: u8,
        origin: Origin,
        end: Option<(usize, f64)>,
    ) {
        if self.pending.len() < GATES {
            let gate = self.gate(key, origin, end);
            self.pending.push((gate, velocity));
        }
    }

    fn gate(&mut self, key: u8, origin: Origin, end: Option<(usize, f64)>) -> Gate {
        let id = self.id;
        self.id = (id + 1) & 0x7fff_ffff;
        Gate {
            off: NoteEdge {
                frame: end.map_or(usize::MAX, |(frame, _)| frame),
                id,
                key,
                velocity: None,
            },
            origin,
            end: end.map(|(_, beat)| beat),
        }
    }

    pub(crate) fn release_keyboard(&mut self, pitch: Option<u8>) {
        self.release(pitch.is_some(), |gate| {
            gate.origin == Origin::Keyboard && pitch.is_none_or(|key| key == gate.off.key)
        });
    }

    pub(crate) fn release_live(&mut self, keyboard: bool) {
        self.release(false, |gate| keyboard || gate.origin != Origin::Keyboard);
    }

    fn release(&mut self, keep_attack: bool, matches: impl Fn(&Gate) -> bool) {
        self.pending.retain_mut(|(gate, _)| {
            if !matches(gate) {
                return true;
            }
            // A tap can arrive entirely before the next callback. Keep its
            // attack for a key release, but not for a transport or route change.
            gate.off.frame = 0;
            keep_attack
        });
        for gate in self.active.iter_mut().filter(|gate| matches(gate)) {
            gate.end = None;
            gate.off.frame = 0;
        }
    }

    fn retime(&mut self, update: impl Fn(&Gate) -> Option<f64>, at: impl Fn(f64) -> f64) {
        for gate in self.active.iter_mut().filter(|gate| gate.end.is_some()) {
            gate.end = update(gate);
            gate.off.frame = gate.end.map_or(0, |end| frame_index(at(end)));
        }
    }

    pub(super) fn tempo(&mut self, at: impl Fn(f64) -> f64) {
        self.retime(|gate| gate.end, at);
        self.params.reset();
    }

    pub(super) fn edit(&mut self, track: &Track, frame: usize, at: impl Fn(f64) -> f64) {
        self.retime(
            |gate| {
                let Origin::Scheduled { id, pass } = gate.origin else {
                    return gate.end;
                };
                let note = track.sounding_note_number(id, pass)?;
                (!note.clip.muted()
                    && note.note.pitch().midi() == gate.off.key
                    && frame_index(at(note.start.beats())) <= frame)
                    .then(|| note.end.beats())
            },
            &at,
        );
    }

    pub(super) fn adopt<'a>(&mut self, sounding: impl Fn(u64) -> Option<Sounding<'a>>) {
        for gate in &mut self.active {
            if let Origin::Preview(serial) = gate.origin
                && gate.end.is_some()
                && let Some(note) = sounding(serial)
                && note.note.pitch().midi() == gate.off.key
            {
                gate.origin = Origin::Scheduled {
                    id: note_id(note.note),
                    pass: note.pass,
                };
            }
        }
    }

    pub(super) fn refill(
        &mut self,
        track: &Track,
        next: &mut Cursor,
        range: Range<usize>,
        time_at: &impl Fn(usize) -> BlockTime,
        at: &impl Fn(f64) -> f64,
        automation: Option<AutomationFrame>,
    ) -> u64 {
        let loads = self.processor.state_loads();
        if loads != self.state_loads {
            self.state_loads = loads;
            self.params.reset();
        }
        self.start = range.start;
        let mut start = range.start;
        let mut overloads = 0;
        while !self.failed && start < range.end {
            let time = time_at(start);
            let project = automation.map(|clock| {
                let offset = if time.playing { start - range.start } else { 0 };
                (
                    clock.project_frame.saturating_add(offset),
                    clock.frames_per_beat,
                )
            });
            let limit = if time.playing
                && self.params.lanes.is_some()
                && let Some((song, _)) = project
            {
                range
                    .end
                    .min(start.saturating_add((song_block_end(song) - song).max(1)))
            } else {
                range.end
            };
            self.edges.clear();
            let mut end = start;
            while end < limit
                && self.collect(track, next, end, time.playing && automation.is_some(), at)
            {
                end += 1;
            }
            let reset = end == start;
            if reset {
                // An indivisible sample exceeded capacity. Clear every held
                // gate together and resume at the first unconsumed sample.
                self.clear_gates();
                *next = track.seek(|beat| frame_index(at(beat.beats())) <= start);
                overloads += 1;
                end += 1;
            }
            let mut params = project.map_or([].as_slice(), |(song, frames_per_beat)| {
                let len = if time.playing { end - start } else { 1 };
                self.params.refill(
                    song..song.saturating_add(len),
                    frames_per_beat,
                    start,
                    time.playing,
                )
            });
            match self.processor.process_live(
                time,
                start - self.start,
                end - start,
                &self.edges,
                &mut params,
                reset,
            ) {
                Ok(true) => {}
                // The reactivated processor has no earlier gates or automation.
                Ok(false) => {
                    self.clear_gates();
                    self.params.reset();
                }
                Err(_) => {
                    self.failed = true;
                    self.stop();
                }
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
        let room = remaining
            .saturating_sub(offs)
            .min(GATES - self.active.len() + offs);
        let Some(mut room) = room
            .checked_sub(self.pending.len())
            .filter(|_| offs <= remaining)
        else {
            return false;
        };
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
            emit(
                &mut self.edges,
                &mut self.keys,
                NoteEdge { frame, ..gate.off },
            );
            false
        });
        for (mut gate, velocity) in self.pending.drain(..) {
            // Release a tap after its onset, even for a one-frame callback.
            gate.off.frame = gate.off.frame.max(frame.saturating_add(1));
            emit(
                &mut self.edges,
                &mut self.keys,
                NoteEdge {
                    frame,
                    velocity: Some(velocity),
                    ..gate.off
                },
            );
            self.active.push(gate);
        }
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
            let gate = self.gate(
                note.note.pitch().midi(),
                Origin::Scheduled {
                    id,
                    pass: note.pass,
                },
                Some((end_frame, note.end.beats())),
            );
            emit(
                &mut self.edges,
                &mut self.keys,
                NoteEdge {
                    frame,
                    velocity: Some(note.note.vel()),
                    ..gate.off
                },
            );
            self.active.push(gate);
        }
        true
    }

    fn held(&self, id: u64, pass: u32, frame: usize) -> bool {
        self.active
            .iter()
            .any(|gate| gate.off.frame > frame && gate.origin == Origin::Scheduled { id, pass })
    }
}

// MIDI1 cannot address individual gates. Keep the first attack until the
// last owner of the key releases it, without cutting another owner's note.
fn emit(edges: &mut Vec<NoteEdge>, keys: &mut Option<[u8; 128]>, edge: NoteEdge) {
    if let Some(keys) = keys {
        let count = &mut keys[usize::from(edge.key)];
        if edge.velocity.is_some() {
            *count += 1;
        } else {
            *count -= 1;
        }
        if *count != u8::from(edge.velocity.is_some()) {
            return;
        }
    }
    edges.push(edge);
}
