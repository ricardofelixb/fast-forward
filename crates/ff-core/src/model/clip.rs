use serde::{Deserialize, Serialize};

use super::{Note, Project, Track};
use crate::{CommandError, Ticks};

/// A non-overlapping window of notes on a track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub(super) id: String,
    pub(super) start: Ticks,
    #[serde(deserialize_with = "Ticks::deserialize_clip_length")]
    pub(super) length: Ticks,
    pub(super) notes: Vec<Note>,
}

impl Clip {
    /// Returns the project-wide clip ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the start of the clip on the song timeline.
    pub fn start(&self) -> Ticks {
        self.start
    }

    /// Returns the duration of the clip.
    pub fn length(&self) -> Ticks {
        self.length
    }

    /// Returns the exclusive end of the clip on the song timeline.
    pub fn end(&self) -> Ticks {
        self.start.plus(self.length)
    }

    /// Returns stored notes ordered by start, pitch, then ID.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub(super) fn move_delta(&self, start: Ticks) -> Result<Ticks, CommandError> {
        let delta = start.minus(self.start);
        if let Some(note) = self.notes.last()
            && note.start.plus(delta) > Ticks::INPUT_LIMIT
        {
            return Err(CommandError::new(
                "invalid_start",
                format!("start would move note {} beyond the beat limit.", note.id),
                "Choose an earlier start.",
            ));
        }
        Ok(delta)
    }

    pub(super) fn shift_by(&mut self, delta: Ticks) {
        self.start = self.start.plus(delta);
        for note in &mut self.notes {
            note.start = note.start.plus(delta);
        }
    }

    pub(super) fn end_to_fit(&self, note_end: Ticks, next_start: Option<Ticks>) -> Ticks {
        if note_end > self.end() {
            bar_end(note_end, next_start)
        } else {
            self.end()
        }
    }
}

impl Project {
    /// Finds a clip and its track by the clip's project-wide ID.
    ///
    /// # Errors
    /// Returns `unknown_clip` with the available clips if the ID does not exist.
    pub fn clip(&self, id: &str) -> Result<(&Track, &Clip), CommandError> {
        let (track, clip) = self.clip_index(id)?;
        let track = &self.tracks[track];
        Ok((track, &track.clips[clip]))
    }

    pub(super) fn clip_index(&self, id: &str) -> Result<(usize, usize), CommandError> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(track, t)| {
                t.clips
                    .iter()
                    .position(|clip| clip.id == id)
                    .map(|clip| (track, clip))
            })
            .ok_or_else(|| self.unknown_clip(id))
    }

    fn unknown_clip(&self, id: &str) -> CommandError {
        let mut names = self
            .tracks
            .iter()
            .flat_map(|track| {
                track.clips.iter().map(|clip| {
                    format!(
                        "{} ({}, beats {} to {})",
                        clip.id,
                        track.id(),
                        clip.start.beats(),
                        clip.end().beats()
                    )
                })
            })
            .collect::<Vec<_>>()
            .join(", ");
        if names.is_empty() {
            names.push_str("none");
        }
        CommandError::new(
            "unknown_clip",
            format!("clip {id:?} does not exist. Clips: {names}."),
            "Use ff clip list to find clip IDs.",
        )
    }
}

pub(super) fn bar_end(note_end: Ticks, next_start: Option<Ticks>) -> Ticks {
    let rounded = note_end.bar_ceil();
    next_start.map_or(rounded, |next| rounded.min(next))
}

impl Track {
    pub(super) fn clip_slot(
        &self,
        subject: std::fmt::Arguments<'_>,
        start: Ticks,
        end: Ticks,
        skip: Option<usize>,
    ) -> Result<usize, CommandError> {
        let mut slot = self.clips.partition_point(|clip| clip.end() <= start);
        if skip == Some(slot) {
            slot += 1;
        }
        if let Some(other) = self.clips.get(slot).filter(|clip| clip.start < end) {
            return Err(CommandError::new(
                "clip_overlap",
                format!(
                    "{subject} would overlap {} (beats {} to {}) on {}.",
                    other.id,
                    other.start.beats(),
                    other.end().beats(),
                    self.id
                ),
                format!("Move or remove {}, or choose another start.", other.id),
            ));
        }
        // The insertion index is for the list after the source has been removed.
        Ok(slot - usize::from(skip.is_some_and(|index| index < slot)))
    }

    // Returns the existing clip's index, or the insertion point for a new clip.
    pub(super) fn placement(&self, start: Ticks) -> Result<usize, usize> {
        let next = self.clips.partition_point(|clip| clip.start <= start);
        if next > 0 && start.minus(self.clips[next - 1].end()) < Ticks::BAR {
            Ok(next - 1)
        } else {
            Err(next)
        }
    }
}
