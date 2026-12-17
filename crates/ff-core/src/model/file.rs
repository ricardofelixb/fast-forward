use std::{collections::BTreeSet, fs, io, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};

use super::{
    Clip, Note, Project, TrackKind,
    clip::{INVALID_CLIP, valid_audio_path},
    sounds::check_unique_names,
};
use crate::{
    CatalogKind, CatalogOrigin, Ticks,
    registry::{
        CLIP_GAIN, CLIP_PITCH_CENTS, LIMITER_GAIN, PAN, TEMPO, TIMING_AMOUNT, VELOCITY, VOLUME,
        id_number,
    },
    write_atomic,
};

const FORMAT: &str = "fast-forward";
const VERSION: u32 = 2;

#[derive(Deserialize)]
struct Header {
    format: String,
    format_version: u32,
}

#[derive(Serialize)]
struct Envelope<'a> {
    format: &'static str,
    format_version: u32,
    #[serde(flatten)]
    project: &'a Project,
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
    /// The diagnostic is in the display message, not repeated as a source.
    #[error("invalid project JSON: {0}")]
    Json(serde_json::Error),
    /// The file belongs to another application.
    #[error("not a Fast Forward project (format: {0:?})")]
    Format(String),
    /// The project requires a different file format version.
    #[error("unsupported project format version {0}; expected {VERSION}")]
    Version(u32),
    /// The project contains inconsistent data.
    #[error("invalid project: {0}")]
    Data(&'static str),
    /// A clip's contents do not match its track or contain invalid audio metadata.
    #[error("invalid project: clip {clip} {reason}")]
    Clip {
        /// The invalid clip's ID.
        clip: String,
        /// What is invalid about the clip.
        reason: &'static str,
    },
    /// Patch assignments or names are inconsistent.
    #[error("invalid project: {0}")]
    Patch(String),
    /// Return or send settings are inconsistent.
    #[error("invalid project: {0}")]
    Mixer(String),
    /// A track's automation lanes or breakpoints are inconsistent.
    #[error("invalid project: {0}")]
    Automation(String),
}

impl From<serde_json::Error> for FileError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl Project {
    /// Loads a project from disk.
    ///
    /// # Errors
    /// Returns a [`FileError`] if the file is unreadable, invalid, or unsupported.
    pub fn load(path: &Path) -> Result<Self, FileError> {
        let bytes = fs::read(path)?;
        let header: Header = serde_json::from_slice(&bytes)?;
        if header.format != FORMAT {
            return Err(FileError::Format(header.format));
        }
        if header.format_version != VERSION {
            return Err(FileError::Version(header.format_version));
        }
        let mut project: Self = serde_json::from_slice(&bytes)?;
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
        if !VOLUME.contains(&self.master.volume_db) {
            return Err(FileError::Data("master volume must be from -60 to 6 dB"));
        }
        if !LIMITER_GAIN.contains(&self.master.limiter_gain_db) {
            return Err(FileError::Data(
                "limiter input gain must be from 0 to 18 dB",
            ));
        }
        if self.next_id.track == 0
            || self.next_id.note == 0
            || self.next_id.clip == 0
            || self.next_id.ret == 0
            || self.next_id.insert == 0
        {
            return Err(FileError::Data("next ID counters must be positive"));
        }
        self.validate_sounds()?;
        for owner in self.control_owners() {
            self.validate_automation(owner)?;
        }
        for track in &self.tracks {
            self.validate_inserts(track)?;
        }
        let (mut tracks, mut clips, mut notes) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut inserts = BTreeSet::new();
        for track in &mut self.tracks {
            let track = Arc::make_mut(track);
            check_id(&track.id, 't', self.next_id.track, &mut tracks)?;
            for insert in &track.inserts {
                let number =
                    id_number(insert.id(), 'i').ok_or(FileError::Data("invalid insert ID"))?;
                check_id_number(Some(number), self.next_id.insert, &mut inserts)?;
            }
            if !VOLUME.contains(&track.volume_db) {
                return Err(FileError::Data("track volume must be from -60 to 6 dB"));
            }
            if !PAN.contains(&track.pan) {
                return Err(FileError::Data("track pan must be from -1 to 1"));
            }
            track.clips.sort_unstable_by_key(Clip::start);
            let mut end = Ticks::ZERO;
            for clip in &mut track.clips {
                check_id(&clip.id, 'c', self.next_id.clip, &mut clips)?;
                if clip.start < Ticks::ZERO || clip.length <= Ticks::ZERO {
                    return Err(FileError::Data(INVALID_CLIP));
                }
                if clip.start < end {
                    return Err(FileError::Data("clips overlap on a track"));
                }
                end = clip.end();
                validate_clip_kind(clip, track.kind)?;
                let window_end = clip.window_end();
                for note in &clip.notes {
                    check_id(&note.id, 'n', self.next_id.note, &mut notes)?;
                    validate_note(note)?;
                    if note.start < clip.start || note.start >= window_end {
                        return Err(FileError::Data("note starts outside its clip"));
                    }
                }
                clip.notes.sort_unstable_by(Note::order);
            }
        }
        self.normalize_returns()?;
        self.master.effects.normalize("master")?;
        for effect in self
            .returns
            .iter()
            .flat_map(|ret| ret.effects())
            .chain(self.master.effects())
        {
            if effect.clap().is_some() {
                check_id_number(
                    id_number(effect.id(), 'i'),
                    self.next_id.insert,
                    &mut inserts,
                )?;
            }
        }
        Ok(())
    }

    fn validate_sounds(&self) -> Result<(), FileError> {
        let names = self
            .patches
            .iter()
            .map(|p| p.name())
            .chain(self.kits.iter().map(|k| k.name()));
        check_unique_names(names).map_err(|err| FileError::Patch(err.to_string()))?;
        for track in &self.tracks {
            if let Some(sound) = track.clap_sound() {
                if track.kind() != TrackKind::Notes {
                    return Err(FileError::Patch(format!(
                        "audio track {} cannot use CLAP {:?}",
                        track.id(),
                        sound.clap_id(),
                    )));
                }
                sound.validate_id(track.id())?;
                continue;
            }
            let reference = track
                .patch()
                .expect("a non-CLAP track has a catalog reference");
            let Some(item) = self.find_sound(reference) else {
                return Err(FileError::Patch(format!(
                    "{} references missing patch {reference:?}",
                    track.id()
                )));
            };
            if track.kind() == TrackKind::Audio && item.kind() == CatalogKind::Kit {
                return Err(FileError::Patch(format!(
                    "audio track {} cannot use kit {reference:?}",
                    track.id()
                )));
            }
        }
        for kit in &self.kits {
            for pad in kit.pads() {
                self.pad_patch(CatalogOrigin::Project, pad).map_err(|err| {
                    FileError::Patch(format!(
                        "kit {:?}, pad {}: {err}",
                        kit.name(),
                        pad.note.midi()
                    ))
                })?;
            }
        }
        Ok(())
    }
}

fn validate_clip_kind(clip: &Clip, kind: TrackKind) -> Result<(), FileError> {
    let invalid = |reason| FileError::Clip {
        clip: clip.id.clone(),
        reason,
    };
    let audio = match (kind, clip.audio()) {
        (TrackKind::Notes, None) => return Ok(()),
        (TrackKind::Notes, Some(_)) => return Err(invalid("holds audio on a note track")),
        (TrackKind::Audio, None) => return Err(invalid("has no audio on an audio track")),
        (TrackKind::Audio, Some(audio)) => audio,
    };
    if !clip.notes.is_empty() {
        return Err(invalid("holds notes on an audio track"));
    }
    if !valid_audio_path(audio.file()) {
        return Err(invalid("has an invalid project-relative audio path"));
    }
    if audio.seconds() <= 0.0 {
        return Err(invalid("must have a positive audio duration"));
    }
    if !audio.valid_offsets() {
        return Err(invalid("has an audio offset outside the file"));
    }
    if !CLIP_GAIN.contains(&audio.gain_db()) {
        return Err(invalid("has audio gain outside -60 to 12 dB"));
    }
    if !CLIP_PITCH_CENTS.contains(&audio.pitch_cents()) {
        return Err(invalid("has audio pitch outside -1200 to 1200 cents"));
    }
    if audio
        .source_tempo()
        .is_some_and(|bpm| !TEMPO.contains(&bpm))
    {
        return Err(invalid("has a source tempo outside 20 to 400 BPM"));
    }
    if audio
        .swing()
        .is_some_and(|swing| !TIMING_AMOUNT.contains(&swing.amount))
    {
        return Err(invalid(
            "has an audio swing amount outside 0 to 100 percent",
        ));
    }
    // A resize can leave the saved fades longer than the current pass.
    if [audio.fade_in(), audio.fade_out(), audio.crossfade()]
        .into_iter()
        .any(|beats| !beats.is_finite() || beats < 0.0)
    {
        return Err(invalid("has an invalid audio fade length"));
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
    check_id_number(number, next, used)
}

fn check_id_number(
    number: Option<u64>,
    next: u64,
    used: &mut BTreeSet<u64>,
) -> Result<(), FileError> {
    if number.is_some_and(|n| n > 0 && n < next && used.insert(n)) {
        Ok(())
    } else {
        Err(FileError::Data(
            "duplicate or invalid ID, or inconsistent next ID counter",
        ))
    }
}
