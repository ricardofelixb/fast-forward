use std::sync::Arc;

use ff_clap::{NoteEdge, OfflineInstrument};
use ff_core::{CommandError, Note, Track};

use crate::{
    automation::{ParamSchedule, prepare_params},
    effects::Stereo,
};

/// The rendered source cache only; inserts and strips still run a frame at a time.
#[derive(Debug)]
pub(crate) struct Hosted {
    track: String,
    id: String,
    state: Option<Arc<[u8]>>,
    edges: Vec<NoteEdge>,
    next: usize,
    start: usize,
    processor: Option<OfflineInstrument>,
    params: ParamSchedule,
    tail: bool,
}

impl Hosted {
    pub(crate) fn new(track: &Track, id: &str) -> Self {
        Self {
            track: track.id().into(),
            id: id.into(),
            state: track.clap_state().cloned(),
            edges: Vec::new(),
            next: 0,
            start: 0,
            processor: None,
            params: ParamSchedule::new(prepare_params(track, None)),
            tail: false,
        }
    }

    pub(crate) fn gate(&mut self, order: usize, note: &Note, start: usize, end: usize) {
        if start < end {
            let on = NoteEdge {
                frame: start,
                id: order,
                key: note.pitch().midi(),
                velocity: Some(note.vel()),
            };
            self.edges.extend([
                on,
                NoteEdge {
                    frame: end,
                    velocity: None,
                    ..on
                },
            ]);
        }
    }

    pub(crate) fn sort(&mut self) {
        self.edges
            .sort_unstable_by_key(|edge| (edge.frame, edge.velocity.is_some(), edge.id));
    }

    pub(crate) fn prepare(&mut self, rate: u32) -> Result<(), CommandError> {
        self.processor = Some(
            ff_clap::prepare_instrument_with_state(&self.id, self.state.clone(), rate)
                .map_err(|err| self.error(err))?,
        );
        Ok(())
    }

    pub(crate) fn refill(
        &mut self,
        start: usize,
        end: usize,
        tempo: f64,
        frames_per_beat: f64,
    ) -> Result<(), CommandError> {
        let next = self.next + self.edges[self.next..].partition_point(|edge| edge.frame < end);
        let Some(processor) = &mut self.processor else {
            return Err(self.error("offline instrument was not prepared"));
        };
        let mut params = self.params.refill(start..end, frames_per_beat, start, true);
        self.tail = processor
            .process(
                start,
                end - start,
                &self.edges[self.next..next],
                &mut params,
                tempo,
            )
            .map_err(|err| self.error(err))?;
        self.start = start;
        self.next = next;
        Ok(())
    }

    pub(crate) const fn pending(&self) -> bool {
        self.tail
    }

    pub(crate) fn sample(&self, frame: usize) -> Stereo {
        self.processor
            .as_ref()
            .map_or([0.0; 2], |processor| processor.sample(frame - self.start))
    }

    fn error(&self, detail: impl std::fmt::Display) -> CommandError {
        unavailable(&self.track, &self.id, detail)
    }
}

/// Reports why a track's CLAP instrument could not be opened or used.
pub fn unavailable(track: &str, id: &str, detail: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "clap_unavailable",
        format!("{track}: CLAP instrument {id:?}: {detail}"),
        "Check that a compatible instrument with this descriptor ID is installed.",
    )
}
