use std::sync::Arc;

use ff_core::{Note, Sounding, Track};

use crate::{
    Pcm,
    blocks::{BlockDsp, NoteFrame},
    graph::{Node, Route},
};

const VOICE_GAIN: f64 = 0.251_188_64; // -12 dB

#[derive(Debug)]
pub(crate) struct Voice {
    states: Vec<BlockDsp>,
    buffers: Vec<f32>,
    active: Option<Active>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NoteOn {
    pub(crate) start: usize,
    end: usize,
    midi: u8,
    play_pitch: u8,
    velocity: f32,
    seed: u32,
    origin: Origin,
    pub(crate) end_beat: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Scheduled { id: u64, pass: u32 },
    Keyboard,
    Preview(u64),
}

#[derive(Debug)]
struct Active {
    note: NoteOn,
    free: usize,
    order: usize,
    gate: Gate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Open,
    Deferred,
    Released,
}

impl Active {
    fn release_gate(&mut self, frame: usize, release: usize) {
        self.note.end = frame;
        self.free = frame.saturating_add(release);
        self.gate = Gate::Released;
    }
}

impl NoteOn {
    pub(crate) fn is_project_note(&self) -> bool {
        self.end_beat.is_some() && matches!(self.origin, Origin::Scheduled { .. })
    }

    fn held_at(&self, frame: usize) -> bool {
        self.is_project_note() && frame <= self.end
    }

    pub(crate) fn new(sounding: Sounding<'_>, start: usize, end: usize) -> Self {
        let note = sounding.note;
        // FNV-1a maps stable note IDs to deterministic, non-sequential seeds.
        let seed = note.id().bytes().fold(2_166_136_261, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
        });
        Self {
            start,
            end,
            midi: note.pitch().midi(),
            play_pitch: note.pitch().midi(),
            velocity: f32::from(note.vel()) / 127.0,
            seed,
            origin: Origin::Scheduled {
                id: note_id(note),
                pass: sounding.pass,
            },
            end_beat: None,
        }
    }

    pub(crate) fn receive_pitch(&self) -> u8 {
        self.midi
    }

    pub(crate) fn with_play_pitch(self, play_pitch: u8) -> Self {
        Self { play_pitch, ..self }
    }

    pub(crate) fn keyboard(midi: u8, velocity: u8, start: usize) -> Self {
        Self {
            start,
            end: usize::MAX,
            midi,
            play_pitch: midi,
            velocity: f32::from(velocity) / 127.0,
            seed: u32::from(midi),
            origin: Origin::Keyboard,
            end_beat: None,
        }
    }

    pub(crate) fn timed_keyboard(midi: u8, velocity: u8, start: usize, end: usize) -> Self {
        Self {
            end,
            ..Self::keyboard(midi, velocity, start)
        }
    }

    pub(crate) fn preview(
        midi: u8,
        velocity: u8,
        serial: u64,
        start: usize,
        end: usize,
        end_beat: f64,
    ) -> Self {
        Self {
            end,
            origin: Origin::Preview(serial),
            end_beat: Some(end_beat),
            ..Self::keyboard(midi, velocity, start)
        }
    }
}

pub(crate) fn slot(orders: impl Iterator<Item = Option<usize>> + Clone) -> usize {
    orders
        .clone()
        .position(|order| order.is_none())
        .unwrap_or_else(|| {
            orders
                .enumerate()
                .min_by_key(|&(_, order)| order)
                .expect("a graph always has voice slots")
                .0
        })
}

pub(crate) fn end_beat(sounding: Sounding<'_>, has_hold: bool) -> f64 {
    if !has_hold && sounding.start == sounding.note.start() && sounding.end == sounding.note.end() {
        // Preserve legacy rounding without hold. Pedal edges use the end tick.
        sounding.note.start().beats() + sounding.note.length().beats()
    } else {
        sounding.end.beats()
    }
}

pub(crate) fn note_id(note: &Note) -> u64 {
    note.id()
        .strip_prefix('n')
        .and_then(|id| id.parse().ok())
        .expect("validated numeric note identifier")
}

impl Voice {
    pub(crate) fn new(nodes: &[Node]) -> Self {
        Self {
            states: nodes.iter().map(|node| node.template).collect(),
            buffers: vec![0.0; nodes.len() + 1],
            active: None,
        }
    }

    pub(crate) fn start(&mut self, note: NoteOn, release: usize, nodes: &[Node], order: usize) {
        self.active = Some(Active {
            note,
            free: note.end.saturating_add(release),
            order,
            gate: Gate::Open,
        });
        self.buffers[0] = note.velocity;
        for (state, node) in self.states.iter_mut().zip(nodes) {
            *state = node.template;
            state.seed(note.seed);
        }
    }

    pub(crate) fn free_at(&self, frame: usize) -> bool {
        self.active
            .as_ref()
            .is_none_or(|active| active.gate != Gate::Deferred && active.free <= frame)
    }

    pub(crate) fn holds(&self, note: &NoteOn, frame: usize) -> bool {
        self.active.as_ref().is_some_and(|active| {
            active.note.origin == note.origin
                && active.note.midi == note.midi
                && (active.note.held_at(frame) || active.gate == Gate::Deferred)
        })
    }

    pub(crate) fn order(&self) -> Option<usize> {
        self.active.as_ref().map(|active| active.order)
    }

    pub(crate) fn configure(&mut self, index: usize, settings: [f64; 6]) {
        self.states[index].configure(settings);
    }

    pub(crate) fn release_length(&mut self, release: usize) {
        if let Some(active) = &mut self.active {
            active.free = active.note.end.saturating_add(release);
        }
    }

    pub(crate) fn pedal(&mut self, frame: usize, release: usize, down: bool) {
        let Some(active) = &mut self.active else {
            return;
        };
        if down {
            // Only intercept note-offs as they happen; a release already in progress
            // cannot be caught by pressing the pedal.
            if active.gate == Gate::Open
                && active.note.end == frame
                && matches!(active.note.origin, Origin::Scheduled { .. })
            {
                active.gate = Gate::Deferred;
            }
        } else if active.gate == Gate::Deferred {
            active.release_gate(frame, release);
            active.note.end_beat = None;
        }
    }

    pub(crate) fn update_note(
        &mut self,
        track: &Track,
        frame: usize,
        release: usize,
        has_hold: bool,
        frame_at: impl Fn(f64) -> usize,
    ) {
        let Some(active) = &mut self.active else {
            return;
        };
        let Origin::Scheduled { id, pass } = active.note.origin else {
            return;
        };
        if !active.note.held_at(frame) && active.gate != Gate::Deferred {
            return;
        }
        if let Some(note) = track.sounding_note_number(id, pass)
            && !note.clip.muted()
            && note.note.pitch().midi() == active.note.midi
            && frame_at(note.start.beats()) <= frame
        {
            active.note.end_beat = Some(end_beat(note, has_hold));
            self.retime(frame, release, frame_at);
        } else {
            self.release(frame, release);
        }
    }

    pub(crate) fn adopt<'a>(
        &mut self,
        frame: usize,
        release: usize,
        has_hold: bool,
        sounding: impl FnOnce(u64) -> Option<Sounding<'a>>,
        frame_at: impl FnOnce(f64) -> usize,
    ) {
        if let Some(active) = &mut self.active
            && active.note.end_beat.is_some()
            && frame <= active.note.end
            && let Origin::Preview(serial) = active.note.origin
            && let Some(note) = sounding(serial)
            && note.note.pitch().midi() == active.note.midi
        {
            active.note.origin = Origin::Scheduled {
                id: note_id(note.note),
                pass: note.pass,
            };
            active.note.end_beat = Some(end_beat(note, has_hold));
            self.retime(frame, release, frame_at);
        }
    }

    pub(crate) fn retime(&mut self, frame: usize, release: usize, end: impl FnOnce(f64) -> usize) {
        if let Some(active) = &mut self.active
            && let Some(beat) = active.note.end_beat
            && (frame <= active.note.end || active.gate == Gate::Deferred)
        {
            let end = end(beat).max(frame);
            if active.gate != Gate::Deferred || end > frame {
                active.gate = Gate::Open;
                active.note.end = end;
                active.free = end.saturating_add(release);
            }
        }
    }

    pub(crate) fn release(&mut self, frame: usize, release: usize) {
        if let Some(active) = &mut self.active {
            if active.gate == Gate::Deferred
                || (active.note.end_beat.is_some() && frame <= active.note.end)
            {
                active.release_gate(frame, release);
            }
            active.note.end_beat = None;
        }
    }

    pub(crate) fn release_keyboard(&mut self, pitch: Option<u8>, frame: usize, release: usize) {
        if let Some(active) = &mut self.active
            && active.note.origin == Origin::Keyboard
            && frame < active.note.end
            && pitch.is_none_or(|pitch| active.note.midi == pitch)
        {
            active.note.end = frame;
            active.free = frame.saturating_add(release);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the mix uses f32 voice samples"
    )]
    pub(crate) fn sample(
        &mut self,
        frame: usize,
        nodes: &[Node],
        output: &[Route],
        samples: &[Arc<Pcm>],
        fade: bool,
        voice_sum: &mut [f32],
    ) -> f32 {
        let Some(active) = &self.active else {
            return 0.0;
        };
        let deferred = active.gate == Gate::Deferred;
        if !deferred && frame >= active.free {
            self.active = None;
            return 0.0;
        }
        let note = active.note;
        let context = NoteFrame {
            midi: note.play_pitch,
            velocity: note.velocity,
            age: frame - note.start,
            held: if deferred { frame } else { note.end } - note.start,
        };
        for (i, (state, node)) in self.states.iter_mut().zip(nodes).enumerate() {
            let inputs = std::array::from_fn(|port| {
                Route::sum(&node.inputs[port], &self.buffers, node.defaults[port])
            });
            self.buffers[i + 1] = state.sample_with(inputs, context, samples);
        }
        let gain = if fade && !deferred && frame >= note.end {
            VOICE_GAIN * (active.free - frame) as f64 / (active.free - note.end) as f64
        } else {
            VOICE_GAIN
        };
        for (sum, &sample) in voice_sum.iter_mut().zip(&self.buffers) {
            *sum += (f64::from(sample) * gain) as f32;
        }
        (Route::sum(output, &self.buffers, 0.0) * gain) as f32
    }
}
