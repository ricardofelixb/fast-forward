use ff_core::{CatalogPayload, Project, Track};

use crate::{
    AudioPool, CompiledPatch, automation::AutomationFrame, effects::Stereo, graph, voice::NoteOn,
};

/// The graphs and receive routing are prepared together before playback.
#[derive(Debug)]
pub(crate) enum Instrument {
    Plain(Box<CompiledPatch>),
    Kit(Box<DrumKit>),
}

#[derive(Debug)]
pub(crate) struct DrumKit {
    receive: [Option<u8>; 128],
    pads: Vec<PadGraph>,
}

#[derive(Debug)]
struct PadGraph {
    pitch: u8,
    graph: CompiledPatch,
}

impl Instrument {
    pub(crate) fn compile(project: &Project, track: &Track, rate: u32, pool: &AudioPool) -> Self {
        let Ok(entry) = project.resolve_sound(track.patch()) else {
            return Self::silent(rate, pool);
        };
        match entry.payload {
            CatalogPayload::Patch(patch) => {
                Self::Plain(Box::new(graph::build_track(patch, track, rate, pool)))
            }
            CatalogPayload::Kit(kit) => {
                let mut receive = [None; 128];
                let mut pads = Vec::with_capacity(kit.pads().len());
                for pad in kit.pads() {
                    let Ok(patch) = project.pad_patch(entry.id.origin, pad) else {
                        continue;
                    };
                    receive[usize::from(pad.note.midi())] =
                        Some(u8::try_from(pads.len()).expect("a kit has at most eight pads"));
                    pads.push(PadGraph {
                        pitch: pad.pitch.midi(),
                        graph: graph::build(Some(patch), rate, pool),
                    });
                }
                Self::Kit(Box::new(DrumKit { receive, pads }))
            }
            _ => Self::silent(rate, pool),
        }
    }

    pub(crate) fn silent(rate: u32, pool: &AudioPool) -> Self {
        Self::Plain(Box::new(graph::build(None, rate, pool)))
    }

    pub(crate) fn each_graph(&mut self, mut apply: impl FnMut(&mut CompiledPatch)) {
        match self {
            Self::Plain(graph) => apply(graph),
            Self::Kit(kit) => {
                for pad in &mut kit.pads {
                    apply(&mut pad.graph);
                }
            }
        }
    }

    pub(crate) fn trigger(&mut self, note: NoteOn, frame: usize) {
        if let Some((graph, note)) = self.route(note) {
            self.graph_mut(graph).trigger(note, frame);
        }
    }

    pub(crate) fn release_keyboard(&mut self, pitch: Option<u8>, frame: usize) {
        self.each_graph(|graph| graph.release_keyboard(pitch, frame));
    }

    pub(crate) fn release_live(&mut self, frame: usize, include_keyboard: bool) {
        self.each_graph(|graph| {
            graph.release(frame);
            if include_keyboard {
                graph.release_keyboard(None, frame);
            }
        });
    }

    pub(crate) fn graph_count(&self) -> usize {
        match self {
            Self::Plain(_) => 1,
            Self::Kit(kit) => kit.pads.len(),
        }
    }

    pub(crate) fn route(&self, note: NoteOn) -> Option<(usize, NoteOn)> {
        match self {
            Self::Plain(_) => Some((0, note)),
            Self::Kit(kit) => {
                let pad = usize::from((*kit.receive.get(usize::from(note.receive_pitch()))?)?);
                Some((pad, note.with_play_pitch(kit.pads[pad].pitch)))
            }
        }
    }

    pub(crate) fn release(&self, graph: usize) -> usize {
        match self {
            Self::Plain(patch) => patch.release,
            Self::Kit(kit) => kit.pads[graph].graph.release,
        }
    }

    pub(crate) fn start(&mut self, graph: usize, slot: usize, note: NoteOn) {
        self.graph_mut(graph).start(slot, note);
    }

    fn graph_mut(&mut self, graph: usize) -> &mut CompiledPatch {
        match self {
            Self::Plain(patch) => patch,
            Self::Kit(kit) => &mut kit.pads[graph].graph,
        }
    }

    pub(crate) fn sample(&mut self, frame: usize, time: AutomationFrame) -> Stereo {
        match self {
            Self::Plain(patch) => patch.sample(frame, Some(time)),
            Self::Kit(kit) => kit.pads.iter_mut().fold([0.0; 2], |[l, r], pad| {
                let [a, b] = pad.graph.sample(frame, None);
                [l + a, r + b]
            }),
        }
    }

    pub(crate) fn pending(&self) -> bool {
        match self {
            Self::Plain(patch) => patch.pending(),
            Self::Kit(kit) => kit.pads.iter().any(|pad| pad.graph.pending()),
        }
    }
}
