use std::path::{Component, Path};

use serde::{Deserialize, Deserializer, Serialize, de};

use super::{Note, Project, Track};
use crate::{CommandError, Ticks, registry::CLIP_LOOPS};

pub(super) const INVALID_CLIP: &str = "clip has an invalid start, length, or loop count";

/// A window of notes or audio that plays one or more times on a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub(super) id: String,
    pub(super) start: Ticks,
    #[serde(deserialize_with = "Ticks::deserialize_clip_length")]
    pub(super) length: Ticks,
    #[serde(deserialize_with = "deserialize_loops")]
    pub(super) loops: u32,
    #[serde(deserialize_with = "deserialize_audio")]
    pub(super) audio: Option<AudioClip>,
    pub(super) notes: Vec<Note>,
}

/// A reference to audio stored outside the project file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    file: String,
    seconds: f64,
    offset: f64,
    gain_db: f64,
}

impl AudioClip {
    pub(super) fn imported(file: String, seconds: f64) -> Result<Self, CommandError> {
        if !valid_audio_path(&file) || file.contains('\\') || !seconds.is_finite() || seconds <= 0.0
        {
            return Err(CommandError::new(
                "invalid_command",
                "audio import requires a project-relative path and positive duration.",
                "Run ff audio import with the path of an audio file.",
            ));
        }
        Ok(Self {
            file,
            seconds,
            offset: 0.0,
            gain_db: 0.0,
        })
    }

    pub(super) fn set_offset(&mut self, seconds: f64) -> Result<(), CommandError> {
        if !(0.0..self.seconds).contains(&seconds) {
            let message = if seconds >= self.seconds {
                format!(
                    "offset {seconds:?} is past the end of {} ({:.2} s).",
                    self.file, self.seconds
                )
            } else {
                "offset must be a nonnegative number of seconds.".into()
            };
            return Err(CommandError::new(
                "invalid_offset",
                message,
                "Pass an offset from zero to just before the end of the file.",
            ));
        }
        self.offset = seconds;
        Ok(())
    }

    pub(super) fn set_gain(&mut self, db: f64) {
        self.gain_db = db;
    }

    /// Returns the path relative to the project folder.
    pub fn file(&self) -> &str {
        &self.file
    }

    /// Returns the duration of the source file in seconds.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// Returns where each pass starts within the file, in seconds.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// Returns the clip gain in decibels.
    pub fn gain_db(&self) -> f64 {
        self.gain_db
    }
}

pub(super) fn valid_audio_path(file: &str) -> bool {
    !file.is_empty()
        && file.len() <= 255
        && !Path::new(file).components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
}

fn deserialize_audio<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AudioClip>, D::Error> {
    Option::<AudioClip>::deserialize(deserializer)
}

fn deserialize_loops<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let Ok(count) = u32::deserialize(deserializer) else {
        return Err(de::Error::custom(INVALID_CLIP));
    };
    if CLIP_LOOPS.contains(&count) {
        Ok(count)
    } else {
        Err(de::Error::custom(INVALID_CLIP))
    }
}

impl Clip {
    pub(super) const fn empty(
        id: String,
        start: Ticks,
        length: Ticks,
        audio: Option<AudioClip>,
    ) -> Self {
        Self {
            id,
            start,
            length,
            loops: 1,
            audio,
            notes: Vec::new(),
        }
    }

    /// Returns the project-wide clip ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the start of the clip on the song timeline.
    pub fn start(&self) -> Ticks {
        self.start
    }

    /// Returns the duration of one pass through the clip.
    pub fn length(&self) -> Ticks {
        self.length
    }

    /// Returns the number of times the clip plays.
    pub fn loops(&self) -> u32 {
        self.loops
    }

    /// Returns the audio reference for an audio clip.
    pub fn audio(&self) -> Option<&AudioClip> {
        self.audio.as_ref()
    }

    /// Returns the exclusive end of the last pass on the song timeline.
    pub fn end(&self) -> Ticks {
        self.start.plus(self.span())
    }

    pub(super) fn span(&self) -> Ticks {
        self.length.times(self.loops)
    }

    pub(super) fn window_end(&self) -> Ticks {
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
        let end = self.window_end();
        if self.loops == 1 && note_end > end {
            bar_end(note_end, next_start)
        } else {
            end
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
        if let Some(index) = next.checked_sub(1) {
            let clip = &self.clips[index];
            let end = clip.end();
            if start < end || (clip.loops == 1 && start.minus(end) < Ticks::BAR) {
                return Ok(index);
            }
        }
        Err(next)
    }
}
