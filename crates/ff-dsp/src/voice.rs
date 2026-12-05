use ff_core::Note;

use crate::{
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
    velocity: f32,
    seed: u32,
}

#[derive(Debug)]
struct Active {
    note: NoteOn,
    free: usize,
}

impl NoteOn {
    pub(crate) fn new(note: &Note, start: usize, end: usize) -> Self {
        // FNV-1a maps stable note IDs to deterministic, non-sequential seeds.
        let seed = note.id().bytes().fold(2_166_136_261, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
        });
        Self {
            start,
            end,
            midi: note.pitch().midi(),
            velocity: f32::from(note.vel()) / 127.0,
            seed,
        }
    }
}

impl Voice {
    pub(crate) fn new(nodes: &[Node]) -> Self {
        Self {
            states: nodes.iter().map(|node| node.template).collect(),
            buffers: vec![0.0; nodes.len() + 1],
            active: None,
        }
    }

    pub(crate) fn start(&mut self, note: NoteOn, release: usize, nodes: &[Node]) {
        self.active = Some(Active {
            note,
            free: note.end.saturating_add(release),
        });
        self.buffers[0] = note.velocity;
        for (state, node) in self.states.iter_mut().zip(nodes) {
            *state = node.template;
            state.seed(note.seed);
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
        fade: bool,
        voice_sum: &mut [f32],
    ) -> f32 {
        let Some(active) = &self.active else {
            return 0.0;
        };
        if frame >= active.free {
            self.active = None;
            return 0.0;
        }
        let note = active.note;
        let context = NoteFrame {
            midi: note.midi,
            velocity: note.velocity,
            age: frame - note.start,
            held: note.end - note.start,
        };
        for (i, (state, node)) in self.states.iter_mut().zip(nodes).enumerate() {
            let inputs = std::array::from_fn(|port| {
                Route::sum(&node.inputs[port], &self.buffers, node.defaults[port])
            });
            self.buffers[i + 1] = state.sample(inputs, context);
        }
        let gain = if fade && frame >= note.end {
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
