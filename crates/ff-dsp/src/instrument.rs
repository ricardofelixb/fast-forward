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
    pub(crate) fn compile(
        project: &Project,
        track: &Track,
        rate: u32,
        pool: &AudioPool,
        live: bool,
    ) -> Self {
        let Ok(entry) = project.resolve_sound(track.patch()) else {
            return Self::silent(rate, pool);
        };
        match entry.payload {
            CatalogPayload::Patch(patch) => {
                Self::Plain(Box::new(graph::build_track(patch, track, rate, pool)))
            }
            // Live graph edits still address one plain patch until kit live routing.
            CatalogPayload::Kit(kit) if !live => {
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

    pub(crate) fn plain_mut(&mut self) -> &mut Box<CompiledPatch> {
        match self {
            Self::Plain(graph) => graph,
            Self::Kit(_) => unreachable!("live playback currently prepares only plain graphs"),
        }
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
                let pad = usize::from(kit.receive[usize::from(note.receive_pitch())]?);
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
        match self {
            Self::Plain(patch) => patch.start(slot, note),
            Self::Kit(kit) => kit.pads[graph].graph.start(slot, note),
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
