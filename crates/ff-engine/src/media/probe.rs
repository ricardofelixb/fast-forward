//! Resolve and measure the dry sound a tuning target actually plays.

use std::{path::Path, sync::Arc};

use ff_core::{AudioClip, Clip, CommandError, Pad, Patch, Pitch, Project, TrackKind};
use ff_dsp::{
    AudioPool, Audition, Fundamental, SAMPLE_RATE, estimate_fundamental, frames, shift_pitch,
};

use super::{AudioCache, analysis::audio_frames};

pub(crate) enum Target<'a> {
    Clip(&'a Clip, &'a AudioClip),
    Instrument {
        patch: &'a Patch,
        pad: Option<&'a Pad>,
        pitch: Pitch,
    },
}

impl<'a> Target<'a> {
    pub(crate) fn resolve(
        project: &'a Project,
        id: &str,
        pad: Option<Pitch>,
    ) -> Result<Self, CommandError> {
        let unexpected_pad = || {
            CommandError::new(
                "unexpected_pad",
                format!("{id} is not a kit track."),
                "Use --pad only with a kit track ID.",
            )
        };
        let audio_clip_required = |message| {
            CommandError::new(
                "audio_clip_required",
                message,
                "Use fast-forward clip list to find an audio clip ID.",
            )
        };
        if id.starts_with('c') {
            let (_, clip) = project.clip(id)?;
            if pad.is_some() {
                return Err(unexpected_pad());
            }
            let audio = clip
                .audio()
                .ok_or_else(|| audio_clip_required(format!("{id} is a note clip.")))?;
            return Ok(Self::Clip(clip, audio));
        }
        let track = project.track(id)?;
        if track.kind() == TrackKind::Audio {
            return Err(audio_clip_required(format!(
                "{id} is an audio track, not a clip."
            )));
        }
        let reference = track.patch().ok_or_else(|| {
            CommandError::new(
                "hosted_instrument",
                format!("Cannot probe the hosted instrument on {id}."),
                "Render or record that instrument to audio and measure the resulting file.",
            )
        })?;
        if let Ok((kit, resolved)) = project.resolve_kit(reference) {
            let note = pad.ok_or_else(|| {
                CommandError::new(
                    "pad_required",
                    format!("{id} is a kit track and needs --pad NOTE."),
                    format!("Use fast-forward kit show {reference} to see its receive notes."),
                )
            })?;
            let pad = kit.pad(&note.midi().to_string())?;
            return Ok(Self::Instrument {
                patch: project.pad_patch(resolved.origin, pad)?,
                pad: Some(pad),
                pitch: pad.pitch,
            });
        }
        if pad.is_some() {
            return Err(unexpected_pad());
        }
        Ok(Self::Instrument {
            patch: project.patch(reference)?,
            pad: None,
            pitch: Pitch::MIDDLE_C,
        })
    }

    pub(crate) fn measure(
        &self,
        project: &Project,
        directory: Option<&Path>,
    ) -> Result<Option<Fundamental>, CommandError> {
        let mut cache = AudioCache::default();
        cache.set_project_directory(directory);
        let rate = SAMPLE_RATE;
        match self {
            Self::Clip(clip, audio) => {
                let file = audio.file();
                let pcm = cache.load(file, rate).ok_or_else(|| {
                    CommandError::new(
                        "missing_audio",
                        format!("Cannot load audio file {file:?} for {}.", clip.id()),
                        "Restore the file in the project folder or import it again.",
                    )
                })?;
                let mut pool = AudioPool::default();
                let cents = audio.pitch_cents();
                if cents != 0 {
                    pool.insert_shifted(file.to_owned(), cents, Arc::new(shift_pitch(&pcm, cents)));
                }
                pool.insert(file.to_owned(), pcm);
                Ok(estimate_fundamental(
                    audio_frames(&pool, project, clip),
                    rate,
                ))
            }
            Self::Instrument { patch, pitch, .. } => {
                let pool = cache.preview(std::iter::once(*patch), rate)?;
                let sample = Audition::with_audio(
                    patch,
                    rate,
                    pitch.midi(),
                    100,
                    frames(0.5, rate),
                    1.0,
                    &pool,
                )
                .render(frames(1.5, rate));
                Ok(estimate_fundamental(&sample, rate))
            }
        }
    }
}
