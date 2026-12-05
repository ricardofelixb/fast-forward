use std::{collections::BTreeSet, fs, io, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Clip, Note, Project};
use crate::{
    Ticks, factory_patches,
    registry::{TEMPO, VELOCITY, VOLUME},
    write_atomic,
};

const FORMAT: &str = "fast-forward";
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct Envelope<F, P> {
    format: F,
    format_version: u32,
    #[serde(flatten)]
    project: P,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
}

/// A failure to read or write a project file.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// The filesystem operation failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The JSON could not be read or written.
    #[error("invalid project JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The file belongs to another application.
    #[error("not a Fast Forward project (format: {0:?})")]
    Format(String),
    /// The project requires a different file format version.
    #[error("unsupported project format version {0}; expected 1 or {VERSION}")]
    Version(u32),
    /// The project contains inconsistent data.
    #[error("invalid project: {0}")]
    Data(&'static str),
    /// Patch assignments or names are inconsistent.
    #[error("invalid project: {0}")]
    Patch(String),
}

impl Project {
    /// Loads a project from disk, converting version 1 notes to clips.
    ///
    /// # Errors
    /// Returns a [`FileError`] if the file is unreadable, invalid, or unsupported.
    pub fn load(path: &Path) -> Result<Self, FileError> {
        let mut file: Envelope<String, Value> = serde_json::from_slice(&fs::read(path)?)?;
        if file.format != FORMAT {
            return Err(FileError::Format(file.format));
        }
        match file.format_version {
            1 => migrate_v1(&mut file.project)?,
            VERSION => (),
            other => return Err(FileError::Version(other)),
        }
        let mut project: Self = serde_json::from_value(file.project)?;
        project.normalize()?;
        Ok(project)
    }

    /// Atomically replaces a project file with the current project.
    ///
    /// # Errors
    /// Returns a [`FileError`] if serialization or the filesystem operation fails.
    pub fn save(&self, path: &Path) -> Result<(), FileError> {
        self.save_file(path, true)
    }

    /// Saves a project only if the target path does not already exist.
    ///
    /// # Errors
    /// Returns a [`FileError`] if the target exists or writing fails.
    pub fn save_new(&self, path: &Path) -> Result<(), FileError> {
        self.save_file(path, false)
    }

    fn save_file(&self, path: &Path, replace: bool) -> Result<(), FileError> {
        write_atomic(path, replace, |file| self.write_json(file, None))
    }

    /// Writes project JSON with an optional document revision for state queries.
    ///
    /// # Errors
    /// Returns a [`FileError`] if serialization or writing fails.
    pub fn write_json(
        &self,
        mut out: impl io::Write,
        revision: Option<u64>,
    ) -> Result<(), FileError> {
        serde_json::to_writer_pretty(
            &mut out,
            &Envelope {
                format: FORMAT,
                format_version: VERSION,
                project: self,
                revision,
            },
        )?;
        out.write_all(b"\n")?;
        Ok(())
    }

    fn normalize(&mut self) -> Result<(), FileError> {
        if !TEMPO.contains(&self.tempo) {
            return Err(FileError::Data("tempo must be from 20 to 400 BPM"));
        }
        if self.next_id.track == 0 || self.next_id.note == 0 || self.next_id.clip == 0 {
            return Err(FileError::Data("next ID counters must be positive"));
        }
        let mut patches: BTreeSet<_> = factory_patches().iter().map(crate::Patch::name).collect();
        for patch in &self.patches {
            if !patches.insert(patch.name()) {
                return Err(FileError::Patch(format!(
                    "duplicate or reserved patch name {:?}",
                    patch.name()
                )));
            }
        }
        let (mut tracks, mut clips, mut notes) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for track in &mut self.tracks {
            if !patches.contains(track.patch()) {
                return Err(FileError::Patch(format!(
                    "{} references missing patch {:?}",
                    track.id(),
                    track.patch()
                )));
            }
            let track = Arc::make_mut(track);
            check_id(&track.id, 't', self.next_id.track, &mut tracks)?;
            if !VOLUME.contains(&track.volume_db) {
                return Err(FileError::Data("track volume must be from -60 to 6 dB"));
            }
            track.clips.sort_unstable_by_key(Clip::start);
            let mut end = Ticks::ZERO;
            for clip in &mut track.clips {
                check_id(&clip.id, 'c', self.next_id.clip, &mut clips)?;
                if clip.start < Ticks::ZERO || clip.length <= Ticks::ZERO {
                    return Err(FileError::Data("clip has an invalid start or length"));
                }
                if clip.start < end {
                    return Err(FileError::Data("clips overlap on a track"));
                }
                end = clip.end();
                for note in &clip.notes {
                    check_id(&note.id, 'n', self.next_id.note, &mut notes)?;
                    validate_note(note)?;
                    if note.start < clip.start || note.start >= end {
                        return Err(FileError::Data("note starts outside its clip"));
                    }
                }
                clip.notes.sort_unstable_by(Note::order);
            }
        }
        Ok(())
    }
}

fn migrate_v1(project: &mut Value) -> Result<(), FileError> {
    let mut next_clip = 1_u64;
    if let Some(tracks) = project.get_mut("tracks").and_then(Value::as_array_mut) {
        for track in tracks.iter_mut().filter_map(Value::as_object_mut) {
            let notes: Vec<Note> =
                serde_json::from_value(track.remove("notes").unwrap_or_default())?;
            let mut clips = Vec::new();
            if let Some(first) = notes.first() {
                let (mut start, mut end) = (first.start, Ticks::ZERO);
                for note in &notes {
                    validate_note(note)?;
                    start = start.min(note.start);
                    end = end.max(note.start.plus(note.length));
                }
                let start = start.bar_floor();
                clips.push(Clip {
                    id: format!("c{next_clip}"),
                    start,
                    length: end.bar_ceil().minus(start),
                    notes,
                });
                next_clip += 1;
            }
            track.insert("clips".into(), serde_json::to_value(clips)?);
        }
    }
    if let Some(counters) = project.get_mut("next_id").and_then(Value::as_object_mut) {
        counters.insert("clip".into(), next_clip.into());
    }
    Ok(())
}

fn validate_note(note: &Note) -> Result<(), FileError> {
    if note.start < Ticks::ZERO || note.length <= Ticks::ZERO || !VELOCITY.contains(&note.vel) {
        return Err(FileError::Data(
            "note has an invalid start, length, or velocity",
        ));
    }
    Ok(())
}

fn check_id(id: &str, prefix: char, next: u64, used: &mut BTreeSet<u64>) -> Result<(), FileError> {
    let number = id.strip_prefix(prefix).and_then(|n| n.parse::<u64>().ok());
    if number.is_some_and(|n| n > 0 && n < next && used.insert(n)) {
        Ok(())
    } else {
        Err(FileError::Data(
            "duplicate or invalid ID, or inconsistent next ID counter",
        ))
    }
}
