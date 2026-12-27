pub(crate) mod hosted;

use ff_core::{CatalogPayload, Pad, Patch, Project, Track};

use crate::{
    AudioPool, CompiledPatch,
    automation::{AutomationFrame, hold_down, hold_position},
    effects::Stereo,
    frames, graph,
    voice::NoteOn,
};

/// The graphs and receive routing are prepared together before playback.
#[derive(Debug)]
pub(crate) enum Instrument {
    Plain(Box<CompiledPatch>),
    Kit(Box<DrumKit>),
    Hosted(Box<crate::mixer::hosted::Hosted>),
    Unavailable,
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
        let Some(entry) = project.track_sound(track) else {
            return Self::Unavailable;
        };
        match entry.payload {
            CatalogPayload::Patch(patch) => {
                Self::Plain(Box::new(graph::build_track(patch, track, rate, pool)))
            }
            CatalogPayload::Kit(kit) => Self::kit(
                kit.pads()
                    .iter()
                    .filter_map(|pad| Some((pad, project.pad_patch(entry.id.origin, pad).ok()?))),
                rate,
                pool,
            ),
            _ => Self::silent(rate, pool),
        }
    }

    pub(crate) fn kit<'a>(
        targets: impl Iterator<Item = (&'a Pad, &'a Patch)>,
        rate: u32,
        pool: &AudioPool,
    ) -> Self {
        let mut receive = [None; 128];
        let pads = targets
            .enumerate()
            .map(|(index, (pad, patch))| {
                receive[usize::from(pad.note.midi())] =
                    Some(u8::try_from(index).expect("a kit has at most eight pads"));
                PadGraph {
                    pitch: pad.pitch.midi(),
                    graph: graph::build(Some(patch), rate, pool),
                }
            })
            .collect();
        Self::Kit(Box::new(DrumKit { receive, pads }))
    }

    pub(crate) fn silent(rate: u32, pool: &AudioPool) -> Self {
        Self::Plain(Box::new(graph::build(None, rate, pool)))
    }

    pub(crate) fn each_graph(&mut self, mut apply: impl FnMut(&mut CompiledPatch)) {
        match self {
            Self::Unavailable | Self::Hosted(_) => {}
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
        if let Self::Hosted(hosted) = self {
            hosted.release_keyboard(pitch);
        }
        self.each_graph(|graph| graph.release_keyboard(pitch, frame));
    }

    pub(crate) fn release_live(&mut self, frame: usize, include_keyboard: bool) {
        if let Self::Hosted(hosted) = self {
            hosted.release_live(include_keyboard);
        }
        self.each_graph(|graph| {
            graph.release(frame);
            if include_keyboard {
                graph.release_keyboard(None, frame);
            }
        });
    }

    pub(crate) fn graph_count(&self) -> usize {
        match self {
            Self::Unavailable | Self::Hosted(_) => 0,
            Self::Plain(_) => 1,
            Self::Kit(kit) => kit.pads.len(),
        }
    }

    pub(crate) fn route(&self, note: NoteOn) -> Option<(usize, NoteOn)> {
        match self {
            Self::Unavailable | Self::Hosted(_) => None,
            Self::Plain(_) => Some((0, note)),
            Self::Kit(kit) => {
                let pad = usize::from((*kit.receive.get(usize::from(note.receive_pitch()))?)?);
                Some((pad, note.with_play_pitch(kit.pads[pad].pitch)))
            }
        }
    }

    pub(crate) fn release(&self, graph: usize) -> usize {
        match self {
            Self::Unavailable | Self::Hosted(_) => 0,
            Self::Plain(patch) => patch.release,
            Self::Kit(kit) => kit.pads[graph].graph.release,
        }
    }

    pub(crate) fn start(&mut self, graph: usize, slot: usize, note: NoteOn) {
        let graph = self.graph_mut(graph);
        if graph.needs_live_allocator() {
            // Hold and release-length automation change when a voice becomes free.
            graph.trigger(note, note.start);
        } else {
            graph.start(slot, note);
        }
    }

    fn graph_mut(&mut self, graph: usize) -> &mut CompiledPatch {
        match self {
            Self::Unavailable | Self::Hosted(_) => {
                unreachable!("only native instruments allocate graphs")
            }
            Self::Plain(patch) => patch,
            Self::Kit(kit) => &mut kit.pads[graph].graph,
        }
    }

    pub(crate) fn has_hold(&self) -> bool {
        matches!(self, Self::Plain(patch) if patch.hold.is_some())
    }

    /// Extends a natural render past its final note-off if the pedal is down
    /// there and the lane has a later pedal-up. A terminal hold has no such edge.
    pub(crate) fn hold_end(&self, end: f64, seconds_per_beat: f64, rate: u32) -> Option<f64> {
        let Self::Plain(patch) = self else {
            return None;
        };
        let lane = patch.hold.as_ref()?;
        let end_frame = frames(end, rate);
        let position = hold_position(lane, |beat| {
            frames(beat * seconds_per_beat, rate) <= end_frame
        });
        if !hold_down(lane, position) {
            return None;
        }
        let up = lane.points()[position..]
            .iter()
            .find(|point| point.value() == 0.0)?;
        Some(up.beat().beats() * seconds_per_beat)
    }

    pub(crate) fn sample(
        &mut self,
        frame: usize,
        time: Option<AutomationFrame>,
        hold_due: Option<&dyn Fn(f64) -> bool>,
    ) -> Stereo {
        match self {
            Self::Unavailable => [0.0; 2],
            Self::Hosted(hosted) => hosted.sample(frame),
            Self::Plain(patch) => patch.sample(frame, time, hold_due),
            Self::Kit(kit) => kit.pads.iter_mut().fold([0.0; 2], |[l, r], pad| {
                let [a, b] = pad.graph.sample(frame, None, None);
                [l + a, r + b]
            }),
        }
    }

    pub(crate) fn voices_free(&self, frame: usize) -> bool {
        match self {
            Self::Unavailable | Self::Hosted(_) => true,
            Self::Plain(patch) => patch.voices_free(frame),
            Self::Kit(kit) => kit.pads.iter().all(|pad| pad.graph.voices_free(frame)),
        }
    }

    pub(crate) fn pending(&self) -> bool {
        match self {
            Self::Unavailable | Self::Hosted(_) => false,
            Self::Plain(patch) => patch.pending(),
            Self::Kit(kit) => kit.pads.iter().any(|pad| pad.graph.pending()),
        }
    }
}
