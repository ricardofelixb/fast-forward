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
        let clips = || {
            self.tracks()
                .iter()
                .flat_map(|track| track.clips().iter().map(|clip| (track.as_ref(), clip)))
        };
        clips().find(|(_, clip)| clip.id == id).ok_or_else(|| {
            let mut names = clips()
                .map(|(track, clip)| {
                    format!(
                        "{} ({}, beats {} to {})",
                        clip.id,
                        track.id(),
                        clip.start.beats(),
                        clip.end().beats()
                    )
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
        })
    }
}

pub(super) fn bar_end(note_end: Ticks, next_start: Option<Ticks>) -> Ticks {
    let rounded = note_end.bar_ceil();
    next_start.map_or(rounded, |next| rounded.min(next))
}

impl Track {
    pub(super) fn clip_slot(
        &self,
        id: &str,
        start: Ticks,
        end: Ticks,
    ) -> Result<usize, CommandError> {
        let slot = self.clips.partition_point(|clip| clip.end() <= start);
        if let Some(other) = self.clips.get(slot).filter(|clip| clip.start < end) {
            return Err(CommandError::new(
                "clip_overlap",
                format!(
                    "clip {id} would overlap {} (beats {} to {}) on {}.",
                    other.id,
                    other.start.beats(),
                    other.end().beats(),
                    self.id
                ),
                format!("Move or remove {}, or choose another start.", other.id),
            ));
        }
        Ok(slot)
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
