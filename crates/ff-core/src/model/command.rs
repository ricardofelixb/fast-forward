use serde::{Deserialize, Serialize};

use super::{Note, Project, Track};
use crate::{Pitch, Ticks};

/// An edit to apply to a project.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", content = "args")]
pub enum Command {
    /// Add an empty track.
    #[serde(rename = "track add")]
    TrackAdd {
        /// Display name, or the new track's ID when absent.
        name: Option<String>,
    },
    /// Add a pitched event.
    #[serde(rename = "note add")]
    NoteAdd {
        /// ID of the receiving track.
        track: String,
        /// Pitch to play.
        pitch: Pitch,
        /// Start time from beat zero.
        start: Ticks,
        /// Time to hold the note.
        length: Ticks,
        /// MIDI velocity, defaulting to 100 on the wire.
        #[serde(default = "default_velocity")]
        vel: u8,
    },
    /// Change the project tempo.
    #[serde(rename = "tempo set")]
    TempoSet {
        /// Beats per minute.
        bpm: f64,
    },
}

const fn default_velocity() -> u8 {
    100
}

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
    fn new(code: &'static str, message: impl Into<String>, hint: &'static str) -> Self {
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
    #[warn(clippy::wildcard_enum_match_arm)]
    pub fn execute(&mut self, cmd: Command) -> Result<Outcome, CommandError> {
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
                if !(20.0..=400.0).contains(&bpm) {
                    return Err(CommandError::new(
                        "invalid_tempo",
                        "tempo must be from 20 to 400 BPM.",
                        "Pass a BPM in that range.",
                    ));
                }
                self.project.tempo = bpm;
                Outcome::Tempo { tempo: bpm }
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
        let Some(index) = self.project.tracks.iter().position(|track| track.id == id) else {
            let mut names = self
                .project
                .tracks
                .iter()
                .map(|t| format!("{} ({})", t.id, t.name))
                .collect::<Vec<_>>()
                .join(", ");
            if names.is_empty() {
                names.push_str("none");
            }
            return Err(CommandError::new(
                "unknown_track",
                format!("track {id:?} does not exist. Tracks: {names}."),
                "Pass an existing track ID, or add a track first.",
            ));
        };
        if start < Ticks::ZERO {
            return Err(CommandError::new(
                "invalid_start",
                "start must not be negative.",
                "Pass a start at beat zero or later.",
            ));
        }
        if length <= Ticks::ZERO {
            return Err(CommandError::new(
                "invalid_length",
                "length must be positive.",
                "Pass a length of at least one tick.",
            ));
        }
        if !(1..=127).contains(&vel) {
            return Err(CommandError::new(
                "invalid_velocity",
                "velocity must be from 1 to 127.",
                "Pass --vel with a value in that range.",
            ));
        }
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
