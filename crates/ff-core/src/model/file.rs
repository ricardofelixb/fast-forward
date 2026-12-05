use std::{collections::BTreeSet, fs, io, path::Path};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{Note, Project};
use crate::Ticks;

const FORMAT: &str = "fast-forward";
const VERSION: u32 = 1;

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
    #[error("unsupported project format version {0}; expected {VERSION}")]
    Version(u32),
    /// The project contains inconsistent data.
    #[error("invalid project: {0}")]
    Data(&'static str),
}

impl Project {
    /// Loads a version 1 project from disk.
    ///
    /// # Errors
    /// Returns a [`FileError`] if the file is unreadable, invalid, or unsupported.
    pub fn load(path: &Path) -> Result<Self, FileError> {
        let file: Envelope<String, serde_json::Value> = serde_json::from_slice(&fs::read(path)?)?;
        if file.format != FORMAT {
            return Err(FileError::Format(file.format));
        }
        if file.format_version != VERSION {
            return Err(FileError::Version(file.format_version));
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
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        let mut file = NamedTempFile::new_in(parent.unwrap_or_else(|| Path::new(".")))?;
        self.write_json(&mut file, None)?;
        if replace {
            file.persist(path)
        } else {
            file.persist_noclobber(path)
        }
        .map_err(|error| error.error)?;
        Ok(())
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
        if !(20.0..=400.0).contains(&self.tempo) {
            return Err(FileError::Data("tempo must be from 20 to 400 BPM"));
        }
        if self.next_id.track == 0 || self.next_id.note == 0 {
            return Err(FileError::Data("next ID counters must be positive"));
        }
        let (mut tracks, mut notes) = (BTreeSet::new(), BTreeSet::new());
        for track in &mut self.tracks {
            check_id(&track.id, 't', self.next_id.track, &mut tracks)?;
            if !(-60.0..=6.0).contains(&track.volume_db) {
                return Err(FileError::Data("track volume must be from -60 to 6 dB"));
            }
            for note in &track.notes {
                check_id(&note.id, 'n', self.next_id.note, &mut notes)?;
                if note.start < Ticks::ZERO
                    || note.length <= Ticks::ZERO
                    || !(1..=127).contains(&note.vel)
                {
                    return Err(FileError::Data(
                        "note has an invalid start, length, or velocity",
                    ));
                }
            }
            track.notes.sort_unstable_by(Note::order);
        }
        Ok(())
    }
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
