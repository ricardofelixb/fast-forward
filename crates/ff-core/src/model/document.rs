#![warn(clippy::wildcard_enum_match_arm)]

use std::collections::BTreeSet;

use serde::Serialize;

use super::{Note, Project, Track};
use crate::{Command, Pitch, Ticks};

/// The result of a successful edit.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Outcome {
    /// A track was created.
    Track {
        /// The new track's ID.
        track: String,
    },
    /// A note was created.
    Note {
        /// The new note's ID.
        note: String,
    },
    /// The project tempo was set.
    Tempo {
        /// The new tempo in beats per minute.
        tempo: f64,
    },
    /// An edit that does not return a new ID or tempo.
    Changed {
        /// The command that applied.
        command: &'static str,
    },
}

/// An edit that was rejected without changing the project.
#[derive(Debug, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct CommandError {
    code: &'static str,
    message: String,
    hint: &'static str,
}

impl CommandError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            message: message.into(),
            hint,
        }
    }

    /// Returns the machine-readable error code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns an explanation of what went wrong.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns a suggestion for correcting the edit.
    pub fn hint(&self) -> &'static str {
        self.hint
    }
}

/// Owns the project and counts successful edits since it was opened.
#[derive(Debug)]
pub struct Document {
    project: Project,
    revision: u64,
}

impl Document {
    /// Wraps a project at revision zero.
    pub fn new(project: Project) -> Self {
        Self {
            project,
            revision: 0,
        }
    }

    /// Borrows the current project for reading.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Returns the number of successful edits since opening.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Validates and applies one edit, incrementing the revision on success.
    ///
    /// ```
    /// use ff_core::{Command, Document, Project};
    ///
    /// let mut doc = Document::new(Project::new("song"));
    /// doc.execute(Command::TrackAdd { name: Some("lead".into()) })?;
    /// assert_eq!(doc.project().tracks()[0].id(), "t1");
    /// assert_eq!(doc.revision(), 1);
    /// # Ok::<(), ff_core::CommandError>(())
    /// ```
    ///
    /// # Errors
    /// Returns a [`CommandError`] when the edit is invalid or an ID is unavailable.
    pub fn execute(&mut self, cmd: Command) -> Result<Outcome, CommandError> {
        cmd.validate()?;
        let changed = Outcome::Changed {
            command: cmd.spec().name,
        };
        let outcome = match cmd {
            Command::TrackAdd { name } => {
                let track = next_id(&mut self.project.next_id.track, 't')?;
                self.project.tracks.push(Track {
                    id: track.clone(),
                    name: name.unwrap_or_else(|| track.clone()),
                    volume_db: 0.0,
                    muted: false,
                    notes: Vec::new(),
                });
                Outcome::Track { track }
            }
            Command::NoteAdd {
                track,
                pitch,
                start,
                length,
                vel,
            } => self.add_note(&track, pitch, start, length, vel)?,
            Command::TempoSet { bpm } => {
                self.project.tempo = bpm;
                Outcome::Tempo { tempo: bpm }
            }
            Command::LoopSet { start, end } => {
                self.project.loop_region.start = start;
                self.project.loop_region.end = end;
                changed
            }
            Command::LoopOn | Command::LoopOff => {
                self.project.loop_region.enabled = matches!(cmd, Command::LoopOn);
                changed
            }
            Command::TrackRemove { track } => {
                let index = self.project.track_index(&track)?;
                self.project.tracks.remove(index);
                changed
            }
            Command::TrackRename { track, name } => {
                self.track_mut(&track)?.name = name;
                changed
            }
            Command::TrackVolume { track, db } => {
                self.track_mut(&track)?.volume_db = db;
                changed
            }
            Command::TrackMute { track, on } => {
                let track = self.track_mut(&track)?;
                track.muted = on.unwrap_or(!track.muted);
                changed
            }
            Command::NoteSet {
                note,
                pitch,
                start,
                length,
                vel,
            } => {
                let (track, index) = self.note_index(&note)?;
                let notes = &mut self.project.tracks[track].notes;
                let event = &mut notes[index];
                event.pitch = pitch.unwrap_or(event.pitch);
                event.start = start.unwrap_or(event.start);
                event.length = length.unwrap_or(event.length);
                event.vel = vel.unwrap_or(event.vel);
                notes.sort_unstable_by(Note::order);
                changed
            }
            Command::NoteRemove { note } => {
                self.remove_notes(&note)?;
                changed
            }
            Command::NoteClear { track, from, to } => {
                self.track_mut(&track)?
                    .notes
                    .retain(|note| !note.starts_in(from, to));
                changed
            }
        };
        self.revision += 1;
        Ok(outcome)
    }

    fn add_note(
        &mut self,
        id: &str,
        pitch: Pitch,
        start: Ticks,
        length: Ticks,
        vel: u8,
    ) -> Result<Outcome, CommandError> {
        let index = self.project.track_index(id)?;
        let note = next_id(&mut self.project.next_id.note, 'n')?;
        let event = Note {
            id: note.clone(),
            pitch,
            start,
            length,
            vel,
        };
        let notes = &mut self.project.tracks[index].notes;
        let slot = notes.partition_point(|existing| existing.order(&event).is_lt());
        notes.insert(slot, event);
        Ok(Outcome::Note { note })
    }

    fn track_mut(&mut self, id: &str) -> Result<&mut Track, CommandError> {
        let index = self.project.track_index(id)?;
        Ok(&mut self.project.tracks[index])
    }

    fn note_index(&self, id: &str) -> Result<(usize, usize), CommandError> {
        self.project
            .tracks
            .iter()
            .enumerate()
            .find_map(|(track, t)| {
                t.notes
                    .iter()
                    .position(|n| n.id == id)
                    .map(|index| (track, index))
            })
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_note",
                    format!("note {id:?} does not exist."),
                    "Use ff note list to find note IDs.",
                )
            })
    }

    fn remove_notes(&mut self, ids: &[String]) -> Result<(), CommandError> {
        let mut remove = BTreeSet::new();
        for id in ids {
            self.note_index(id)?;
            if !remove.insert(id) {
                return Err(CommandError::new(
                    "invalid_argument",
                    format!("duplicate note ID {id:?}."),
                    "Pass each note ID once.",
                ));
            }
        }
        for track in &mut self.project.tracks {
            track.notes.retain(|note| !remove.contains(&note.id));
        }
        Ok(())
    }
}

impl Project {
    fn track_index(&self, id: &str) -> Result<usize, CommandError> {
        self.tracks
            .iter()
            .position(|track| track.id == id)
            .ok_or_else(|| {
                let mut names = self
                    .tracks
                    .iter()
                    .map(|t| format!("{} ({})", t.id, t.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                if names.is_empty() {
                    names.push_str("none");
                }
                CommandError::new(
                    "unknown_track",
                    format!("track {id:?} does not exist. Tracks: {names}."),
                    "Pass an existing track ID, or add a track first.",
                )
            })
    }
}

fn next_id(counter: &mut u64, prefix: char) -> Result<String, CommandError> {
    let id = *counter;
    *counter = id.checked_add(1).ok_or_else(|| {
        CommandError::new(
            "id_exhausted",
            "no more IDs are available.",
            "Start a new project.",
        )
    })?;
    Ok(format!("{prefix}{id}"))
}
