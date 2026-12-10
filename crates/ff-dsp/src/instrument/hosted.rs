use std::ops::Range;

use ff_clap::{NoteEdge, OfflineInstrument};
use ff_core::{CommandError, Note, Track};

use crate::effects::Stereo;

/// The rendered source cache only; inserts and strips still run a frame at a time.
#[derive(Debug)]
pub(crate) struct Hosted {
    track: String,
    id: String,
    edges: Vec<NoteEdge>,
    next: usize,
    span: Range<usize>,
    processor: Option<OfflineInstrument>,
}

impl Hosted {
    pub(crate) fn new(track: &Track, id: &str) -> Self {
        Self {
            track: track.id().into(),
            id: id.into(),
            edges: Vec::new(),
            next: 0,
            span: 0..0,
            processor: None,
        }
    }

    pub(crate) fn gate(&mut self, order: usize, note: &Note, start: usize, end: usize) {
        if start < end {
            let id = u32::try_from(order).expect("the note schedule fits a CLAP note ID");
            let on = NoteEdge {
                frame: start,
                id,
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
        self.processor =
            Some(ff_clap::prepare_instrument(&self.id, rate).map_err(|err| self.error(err))?);
        Ok(())
    }

    pub(crate) fn refill(
        &mut self,
        start: usize,
        end: usize,
        tempo: f64,
    ) -> Result<(), CommandError> {
        if self.span.contains(&start) {
            return Ok(());
        }
        let next = self.next + self.edges[self.next..].partition_point(|edge| edge.frame < end);
        let Some(processor) = &mut self.processor else {
            return Err(self.error("offline instrument was not prepared"));
        };
        processor
            .process(start, end - start, &self.edges[self.next..next], tempo)
            .map_err(|err| self.error(err))?;
        self.span = start..end;
        self.next = next;
        Ok(())
    }

    pub(crate) fn sample(&self, frame: usize) -> Stereo {
        self.processor.as_ref().map_or([0.0; 2], |processor| {
            processor.sample(frame - self.span.start)
        })
    }

    fn error(&self, detail: impl std::fmt::Display) -> CommandError {
        CommandError::new(
            "clap_unavailable",
            format!("{}: CLAP instrument {:?}: {detail}", self.track, self.id),
            "Check that a compatible instrument with this descriptor ID is installed.",
        )
    }
}
