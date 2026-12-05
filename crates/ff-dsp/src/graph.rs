use std::{array, collections::BTreeMap};

use ff_core::{BlockKind, Cable, NOTE_VELOCITY, Patch, VOICE_OUTPUT};

use crate::{
    blocks::BlockDsp,
    frames,
    voice::{NoteOn, Voice},
};

pub(crate) const POLYPHONY: usize = 16;

/// A patch's resolved routing and preallocated voice state for one track.
#[derive(Debug)]
pub struct CompiledPatch {
    nodes: Vec<Node>,
    output: Vec<Route>,
    voices: [Voice; POLYPHONY],
    pub(crate) release: usize,
    fade: bool,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) template: BlockDsp,
    pub(crate) inputs: [Vec<Route>; 3],
    pub(crate) defaults: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Route {
    source: usize,
    amount: f64,
}

impl Route {
    pub(crate) fn sum(routes: &[Self], buffers: &[f32], base: f64) -> f64 {
        routes.iter().fold(base, |value, route| {
            (value + f64::from(buffers[route.source]) * route.amount).clamp(-f64::MAX, f64::MAX)
        })
    }
}

/// Resolves cable endpoints, orders the blocks and allocates all 16 voices.
pub fn compile(patch: &Patch) -> CompiledPatch {
    build(Some(patch))
}

pub(crate) fn build(patch: Option<&Patch>) -> CompiledPatch {
    let blocks = patch.map_or(&[][..], Patch::blocks);
    let cables = patch.map_or(&[][..], Patch::cables);
    let mut sources = BTreeMap::from([(NOTE_VELOCITY.to_owned(), 0)]);
    let mut nodes = Vec::with_capacity(blocks.len());
    while nodes.len() < blocks.len() {
        for block in blocks {
            let output = format!("{}.out", block.id());
            if sources.contains_key(&output) {
                continue;
            }
            let incoming = || {
                cables.iter().filter_map(|cable| {
                    let (id, port) = cable.to.split_once('.')?;
                    (cable.to != VOICE_OUTPUT && id == block.id()).then_some((port, cable))
                })
            };
            if !incoming().all(|(_, cable)| sources.contains_key(&cable.from)) {
                continue;
            }
            let template = BlockDsp::new(block);
            let mut inputs: [Vec<Route>; 3] = array::from_fn(|_| Vec::new());
            for (port, cable) in incoming() {
                let index = template
                    .input(port)
                    .expect("validated port is handled by its block");
                inputs[index].push(resolve(cable, &sources));
            }
            let mut defaults = [0.0; 3];
            if block.kind() == BlockKind::Amp {
                let cv = template.input("cv").expect("amp has a CV input");
                if inputs[cv].is_empty() {
                    defaults[cv] = 1.0;
                }
            }
            nodes.push(Node {
                template,
                inputs,
                defaults,
            });
            sources.insert(output, nodes.len());
        }
    }
    let output = cables
        .iter()
        .filter(|cable| cable.to == VOICE_OUTPUT)
        .map(|cable| resolve(cable, &sources))
        .collect();
    let envelope = nodes
        .iter()
        .filter_map(|node| node.template.release())
        .max();
    let voices = array::from_fn(|_| Voice::new(&nodes));
    CompiledPatch {
        nodes,
        output,
        voices,
        release: envelope.unwrap_or_else(|| frames(0.005)),
        fade: envelope.is_none(),
    }
}

fn resolve(cable: &Cable, sources: &BTreeMap<String, usize>) -> Route {
    Route {
        source: sources[&cable.from],
        amount: cable.amount.unwrap_or(1.0),
    }
}

impl CompiledPatch {
    pub(crate) fn start(&mut self, slot: usize, note: NoteOn) {
        self.voices[slot].start(note, self.release, &self.nodes);
    }

    pub(crate) fn sample(&mut self, frame: usize) -> f32 {
        self.voices
            .iter_mut()
            .map(|voice| voice.sample(frame, &self.nodes, &self.output, self.fade))
            .sum()
    }
}
