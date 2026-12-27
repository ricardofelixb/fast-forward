use std::{array, collections::BTreeMap, sync::Arc};

use ff_core::{Block, BlockKind, Cable, Lane, NOTE_VELOCITY, Patch, Sounding, Track, VOICE_OUTPUT};

use crate::{
    AudioPool, Pcm, SAMPLE_RATE,
    automation::{
        AutomationFrame, BlockLanes, Cutoff, cutoff_lane, hold_down, hold_lane, hold_position,
    },
    blocks::{BlockDsp, osc_pitch},
    effects::{Effect, Stereo},
    frames,
    ramp::Ramp,
    voice::{NoteOn, Voice},
};

pub(crate) const POLYPHONY: usize = 16;

/// A patch's resolved routing and preallocated state for one track.
#[derive(Debug)]
pub struct CompiledPatch {
    nodes: Vec<Node>,
    rate: u32,
    samples: Vec<Arc<Pcm>>,
    output: Vec<Route>,
    effects: Vec<TrackNode>,
    wet_output: Vec<Route>,
    voice_sum: Vec<f32>,
    stereo: Vec<Stereo>,
    voices: [Voice; POLYPHONY],
    pub(crate) hold: Option<Arc<Lane>>,
    pedal_down: bool,
    pub(crate) release: usize,
    fade: bool,
    order: usize,
}

#[derive(Debug)]
pub(crate) struct Node {
    index: usize,
    settings: Ramp<6>,
    pitch: Ramp<3>,
    lanes: BlockLanes,
    restore: bool,
    cutoff: Cutoff,
    pub(crate) template: BlockDsp,
    pub(crate) inputs: [Vec<Route>; 3],
    pub(crate) defaults: [f64; 3],
}

#[derive(Debug)]
struct TrackNode {
    index: usize,
    effect: Effect,
    lanes: BlockLanes,
    inputs: Vec<Route>,
    audible: bool,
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
    build(Some(patch), SAMPLE_RATE, &AudioPool::default())
}

pub(crate) fn build_track(
    patch: &Patch,
    track: &Track,
    rate: u32,
    pool: &AudioPool,
) -> CompiledPatch {
    let mut graph = build(Some(patch), rate, pool);
    graph.hold = hold_lane(track).cloned().map(Arc::new);
    for node in &mut graph.nodes {
        let block = &patch.blocks()[node.index];
        node.cutoff.lane = cutoff_lane(track, block).cloned().map(Arc::new);
        node.lanes = BlockLanes::new(ff_core::ControlOwner::Track(track), block);
    }
    for node in &mut graph.effects {
        node.lanes = BlockLanes::new(
            ff_core::ControlOwner::Track(track),
            &patch.blocks()[node.index],
        );
    }
    graph
}

impl Node {
    fn new(index: usize, block: &Block, template: BlockDsp, incoming: Vec<(&str, Route)>) -> Self {
        let mut inputs: [Vec<Route>; 3] = array::from_fn(|_| Vec::new());
        for (port, route) in incoming {
            let index = template
                .input(port)
                .expect("validated port is handled by its block");
            inputs[index].push(route);
        }
        let mut defaults = [0.0; 3];
        if block.kind() == BlockKind::Amp {
            let cv = template.input("cv").expect("amp has a CV input");
            if inputs[cv].is_empty() {
                defaults[cv] = 1.0;
            }
        }
        Self {
            index,
            settings: Ramp::new(template.settings()),
            pitch: Ramp::new(osc_pitch(block)),
            lanes: BlockLanes::default(),
            restore: false,
            cutoff: Cutoff::default(),
            template,
            inputs,
            defaults,
        }
    }
}

pub(crate) fn build(patch: Option<&Patch>, rate: u32, pool: &AudioPool) -> CompiledPatch {
    let blocks = patch.map_or(&[][..], Patch::blocks);
    let cables = patch.map_or(&[][..], Patch::cables);
    let mut sources = BTreeMap::from([(NOTE_VELOCITY.to_owned(), 0)]);
    let mut nodes = Vec::new();
    let mut samples = Vec::new();
    order(
        blocks,
        cables,
        "voice",
        &mut sources,
        |index, block, incoming| {
            let binding = block
                .sample()
                .and_then(|reference| pool.get(reference))
                .map(|pcm| {
                    let index = samples.len();
                    samples.push(Arc::clone(pcm));
                    (index, pcm.rate)
                });
            nodes.push(Node::new(
                index,
                block,
                BlockDsp::at_rate(block, rate, binding),
                incoming,
            ));
        },
    );
    let voice_count = sources.len();
    let mut effects = Vec::new();
    order(
        blocks,
        cables,
        "track",
        &mut sources,
        |index, block, incoming| {
            effects.push(TrackNode {
                index,
                effect: Effect::new(block, rate),
                lanes: BlockLanes::default(),
                inputs: incoming.into_iter().map(|(_, route)| route).collect(),
                audible: false,
            });
        },
    );
    let (output, wet_output): (Vec<_>, Vec<_>) = cables
        .iter()
        .filter(|cable| cable.to == VOICE_OUTPUT)
        .map(|cable| resolve(cable, &sources))
        .partition(|route| route.source < voice_count);
    for route in &wet_output {
        effects[route.source - voice_count].audible = true;
    }
    for i in (0..effects.len()).rev() {
        let (upstream, node) = effects.split_at_mut(i);
        if node[0].audible {
            for route in &node[0].inputs {
                if route.source >= voice_count {
                    upstream[route.source - voice_count].audible = true;
                }
            }
        }
    }
    let envelope = nodes
        .iter()
        .filter_map(|node| node.template.release())
        .max();
    let voices = array::from_fn(|_| Voice::new(&nodes));
    CompiledPatch {
        nodes,
        rate,
        samples,
        output,
        voices,
        effects,
        wet_output,
        voice_sum: if voice_count == sources.len() {
            Vec::new()
        } else {
            vec![0.0; voice_count]
        },
        stereo: vec![[0.0; 2]; sources.len()],
        hold: None,
        pedal_down: false,
        release: envelope.unwrap_or_else(|| frames(0.005, rate)),
        fade: envelope.is_none(),
        order: 0,
    }
}

fn order(
    blocks: &[Block],
    cables: &[Cable],
    scope: &str,
    sources: &mut BTreeMap<String, usize>,
    mut add: impl FnMut(usize, &Block, Vec<(&str, Route)>),
) {
    let group = || {
        blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| block.kind().spec().scope == scope)
    };
    let target = sources.len() + group().count();
    while sources.len() < target {
        for (index, block) in group() {
            let output = format!("{}.out", block.id());
            if sources.contains_key(&output) {
                continue;
            }
            let incoming = || {
                cables.iter().filter_map(|cable| {
                    let (id, port) = cable.to.split_once('.')?;
                    (id == block.id()).then_some((port, cable))
                })
            };
            if incoming().all(|(_, cable)| sources.contains_key(&cable.from)) {
                add(
                    index,
                    block,
                    incoming()
                        .map(|(port, cable)| (port, resolve(cable, sources)))
                        .collect(),
                );
                sources.insert(output, sources.len());
            }
        }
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
        self.voices[slot].start(note, self.release, &self.nodes, self.order);
        self.order += 1;
    }

    pub(crate) fn trigger(&mut self, note: NoteOn, frame: usize) {
        // An edit can move an already held note onto the next frame's onset.
        if note.is_project_note() && self.voices.iter().any(|voice| voice.holds(&note, frame)) {
            return;
        }
        let slot = crate::voice::slot(self.voices.iter().map(|voice| {
            if voice.free_at(frame) {
                None
            } else {
                voice.order()
            }
        }));
        self.start(slot, note);
    }

    pub(crate) fn release(&mut self, frame: usize) {
        for voice in &mut self.voices {
            voice.release(frame, self.release);
        }
    }

    pub(crate) fn release_keyboard(&mut self, pitch: Option<u8>, frame: usize) {
        for voice in &mut self.voices {
            voice.release_keyboard(pitch, frame, self.release);
        }
    }

    pub(crate) fn retime(&mut self, frame: usize, end: impl Fn(f64) -> usize) {
        for voice in &mut self.voices {
            voice.retime(frame, self.release, &end);
        }
    }

    pub(crate) fn adopt<'a>(
        &mut self,
        frame: usize,
        sounding: impl Fn(u64) -> Option<Sounding<'a>>,
        frame_at: impl Fn(f64) -> usize,
    ) {
        for voice in &mut self.voices {
            voice.adopt(
                frame,
                self.release,
                self.hold.is_some(),
                &sounding,
                &frame_at,
            );
        }
    }

    pub(crate) fn notes(&mut self, track: &Track, frame: usize, end: impl Fn(f64) -> usize) {
        for voice in &mut self.voices {
            voice.update_note(track, frame, self.release, self.hold.is_some(), &end);
        }
    }

    pub(crate) fn configure(
        &mut self,
        index: usize,
        settings: [f64; 6],
        pitch: [f64; 3],
        frames: usize,
    ) {
        if let Some(node) = self.nodes.iter_mut().find(|node| node.index == index) {
            node.settings.set(settings, frames);
            node.pitch.set(pitch, frames);
        } else if let Some(node) = self.effects.iter_mut().find(|node| node.index == index) {
            let [a, b, c, d, ..] = settings;
            node.effect.configure([a, b, c, d], frames);
        }
    }

    pub(crate) fn change_block_lanes(&mut self, block: usize, lanes: &mut BlockLanes) {
        if let Some(node) = self.effects.iter_mut().find(|node| node.index == block) {
            std::mem::swap(&mut node.lanes, lanes);
        } else if let Some(node) = self.nodes.iter_mut().find(|node| node.index == block) {
            std::mem::swap(&mut node.lanes, lanes);
            // Reapply the base after removing the final lane, even if no ramp is active.
            node.restore = node.lanes.is_empty();
        }
    }

    pub(crate) fn change_cutoff(
        &mut self,
        index: usize,
        lane: &mut Option<Arc<Lane>>,
        time: AutomationFrame,
        frames: usize,
    ) {
        if let Some(node) = self.nodes.iter_mut().find(|node| node.index == index) {
            node.cutoff
                .replace(lane, time, node.settings.value[0], frames);
        }
    }

    pub(crate) fn snap_cutoffs(&mut self) {
        for node in &mut self.nodes {
            node.cutoff.snap();
        }
    }

    pub(crate) fn sample(
        &mut self,
        frame: usize,
        time: Option<AutomationFrame>,
        hold_due: Option<&dyn Fn(f64) -> bool>,
    ) -> Stereo {
        let mut envelope_changed = false;
        for (index, node) in self.nodes.iter_mut().enumerate() {
            let mut settings = node.settings.step();
            node.pitch.step();
            if let Some(time) = time.filter(|_| !node.lanes.is_empty()) {
                node.template.automate(
                    settings.get_or_insert(node.settings.value),
                    node.pitch.value,
                    self.rate,
                    |name| node.lanes.value(name, time),
                );
            } else if std::mem::take(&mut node.restore) {
                settings = Some(node.settings.value);
            }
            if let Some(time) = time
                && let Some(cutoff) = node.cutoff.step(time, node.settings.value[0])
            {
                settings.get_or_insert(node.settings.value)[0] = cutoff;
            }
            if let Some(settings) = settings.filter(|settings| {
                settings.map(f64::to_bits) != node.template.settings().map(f64::to_bits)
            }) {
                let before = node.template.release();
                node.template.configure(settings);
                envelope_changed |= node.template.release() != before;
                for voice in &mut self.voices {
                    voice.configure(index, settings);
                }
            }
        }
        if envelope_changed {
            self.release = self
                .nodes
                .iter()
                .filter_map(|node| node.template.release())
                .max()
                .expect("a changed release implies an envelope");
            for voice in &mut self.voices {
                voice.release_length(self.release);
            }
        }
        let down = self
            .hold
            .as_ref()
            .zip(hold_due)
            .is_some_and(|(lane, due)| hold_down(lane, hold_position(lane, due)));
        if std::mem::replace(&mut self.pedal_down, down) || down {
            for voice in &mut self.voices {
                voice.pedal(frame, self.release, down);
            }
        }
        self.voice_sum.fill(0.0);
        let dry = self
            .voices
            .iter_mut()
            .map(|voice| {
                voice.sample(
                    frame,
                    &self.nodes,
                    &self.output,
                    &self.samples,
                    self.fade,
                    &mut self.voice_sum,
                )
            })
            .sum::<f32>();
        for (buffer, &mono) in self.stereo.iter_mut().zip(&self.voice_sum) {
            buffer.fill(mono);
        }
        for (i, node) in self.effects.iter_mut().enumerate() {
            if node.audible {
                let input = stereo_sum(&node.inputs, &self.stereo, 0.0);
                self.stereo[self.voice_sum.len() + i] =
                    node.effect.process(input, &node.lanes, time);
            }
        }
        stereo_sum(&self.wet_output, &self.stereo, dry)
    }

    pub(crate) fn needs_live_allocator(&self) -> bool {
        self.hold.is_some() || self.nodes.iter().any(|node| node.lanes.contains("release"))
    }

    pub(crate) fn voices_free(&self, frame: usize) -> bool {
        self.voices.iter().all(|voice| voice.free_at(frame))
    }

    pub(crate) fn pending(&self) -> bool {
        self.effects
            .iter()
            .any(|node| node.audible && node.effect.pending())
    }
}

fn stereo_sum(routes: &[Route], buffers: &[Stereo], base: f32) -> Stereo {
    routes.iter().fold([base; 2], |[l, r], route| {
        let [a, b] = buffers[route.source];
        [l + a, r + b]
    })
}
