//! Validate an import and store its source beside the project.

use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::Path,
};

use ff_core::{Command, CommandError, Project, Scale, Ticks};
use ff_dsp::SAMPLE_RATE;

use super::{
    Source,
    analysis::{audio_key, confident_scale, tuning_cents},
    read, render_pool,
};

/// Prepares imports, sample assignments and measured pitch edits.
///
/// # Errors
/// Returns an error if the project is unsaved, the clip cannot be placed, or the audio cannot be read or stored.
pub fn prepare_for_project(
    command: &mut Command,
    project_dir: Option<&Path>,
    project: &Project,
) -> Result<(), CommandError> {
    if let Command::ScaleMatch { clip, resolved } = command {
        *resolved = Some(match_clip(project, project_dir, clip)?);
        return Ok(());
    }
    if let Command::TuneSet {
        target,
        pad,
        to,
        resolved,
    } = command
    {
        *resolved = Some(super::tune::prepare(
            project,
            project_dir,
            target,
            *pad,
            to,
        )?);
        return Ok(());
    }
    if let Command::SampleSet { patch, block, file } = command {
        project.check_sampler(patch, block)?;
        if !file.starts_with("factory:") {
            let dir = audio_folder(project_dir)?;
            let path = Path::new(file);
            let (source, _) = probe_source(path)?;
            *file = store(path, dir, &source)?;
        }
        return Ok(());
    }
    let Command::AudioImport {
        file,
        track,
        start,
        length,
        seconds,
        source_stem,
    } = command
    else {
        return Ok(());
    };
    let dir = audio_folder(project_dir)?;
    if let Some(track) = track.as_deref() {
        project.audio_track(track)?;
    }
    let path = Path::new(file);
    let (source, duration, source_seconds) = probe_import(path, *length, project.tempo())?;
    if let Some(track) = track.as_deref() {
        project.check_audio_import_slot(track, start.unwrap_or(Ticks::ZERO), duration)?;
    }
    let reference = store(path, dir, &source)?;
    *source_stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_owned);
    *file = reference;
    *length = Some(duration);
    *seconds = Some(source_seconds);
    Ok(())
}

fn match_clip(
    project: &Project,
    directory: Option<&Path>,
    id: &str,
) -> Result<(Scale, i32), CommandError> {
    let target = project.require_scale()?;
    let (_, clip) = project.clip(id)?;
    let audio = clip.require_audio()?;
    let pool = render_pool(project, directory, SAMPLE_RATE, Some(audio.file()))?;
    let unknown_key = || {
        CommandError::new(
            "unknown_key",
            format!("could not detect a reliable key for {id}."),
            "Try a clip with a clearer tonic or set its pitch with fast-forward audio pitch.",
        )
    };
    let (estimate, chroma) = audio_key(&pool, project, &[clip]).ok_or_else(unknown_key)?;
    let detected = confident_scale(Some(&estimate)).ok_or_else(unknown_key)?;
    let tuning = i32::from(tuning_cents(&chroma));
    let interval = i32::from(target.root.pitch_class()) - i32::from(detected.root.pitch_class());
    // Wrap to [-6, 5], so a tritone always goes down.
    let semitones = (interval + 6).rem_euclid(12) - 6;
    let delta = if semitones == 0 && tuning.abs() <= 5 {
        0
    } else {
        100 * semitones - tuning
    };
    Ok((detected, audio.pitch_cents() + delta))
}

fn audio_folder(dir: Option<&Path>) -> Result<&Path, CommandError> {
    dir.ok_or_else(|| {
        CommandError::new(
            "project_unsaved",
            "the project has no file yet, so its audio has no folder.",
            "Save it first: fast-forward save song.ffp",
        )
    })
}

fn probe_source(path: &Path) -> Result<(Source, f64), CommandError> {
    // Verify the samples, not just the header, without retaining the decoded PCM.
    let info = read(path, true, None)?;
    let source = Source(info.file);
    if info.frames == 0 {
        return Err(source.unreadable("the file has no audio frames").into());
    }
    Ok((source, info.seconds))
}

fn probe_import(
    path: &Path,
    length: Option<Ticks>,
    tempo: f64,
) -> Result<(Source, Ticks, f64), CommandError> {
    let (source, seconds) = probe_source(path)?;
    let duration = match length {
        Some(length) => length,
        None => Ticks::ceil_beats(seconds * tempo / 60.0).map_err(|error| {
            CommandError::new(
                "invalid_length",
                error.to_string(),
                "Pass a length in beats.",
            )
        })?,
    };
    Ok((source, duration, seconds))
}

fn store(path: &Path, dir: &Path, source: &Source) -> Result<String, CommandError> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let input = path
        .canonicalize()
        .map_err(|error| source.unreadable(error))?;
    let dir = dir
        .canonicalize()
        .map_err(|error| copy_error(source, error))?;
    if let Ok(relative) = input.strip_prefix(&dir) {
        relative_reference(relative, source)
    } else {
        copy_into_project(&input, path, &dir, source)
    }
}

fn relative_reference(path: &Path, source: &Source) -> Result<String, CommandError> {
    let reference = path
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"));
    reference
        .filter(|path| !path.is_empty() && path.len() <= 255 && !path.contains('\\'))
        .ok_or_else(|| copy_error(source, "invalid project-relative audio path"))
}

fn copy_into_project(
    input: &Path,
    path: &Path,
    dir: &Path,
    source: &Source,
) -> Result<String, CommandError> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| copy_error(source, "file name is not valid UTF-8"))?;
    let copy_error = |error| copy_error(source, error);
    let audio = dir.join("audio");
    let mut number = 1_u64;
    loop {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(name);
            let suffix = path.extension().and_then(|ext| ext.to_str());
            suffix.map_or_else(
                || format!("{stem}-{number}"),
                |ext| format!("{stem}-{number}.{ext}"),
            )
        };
        let relative = Path::new("audio").join(candidate);
        let reference = relative_reference(&relative, source)?;
        if number == 1 {
            match fs::create_dir(&audio) {
                Ok(()) => {}
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists
                        && fs::symlink_metadata(&audio).map_err(copy_error)?.is_dir() => {}
                Err(error) => return Err(copy_error(error)),
            }
        }
        let target = dir.join(relative);
        match File::create_new(&target) {
            Ok(mut output) => {
                let result =
                    File::open(input).and_then(|mut input| io::copy(&mut input, &mut output));
                if let Err(error) = result {
                    drop(output);
                    drop(fs::remove_file(target));
                    return Err(copy_error(error));
                }
                return Ok(reference);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if fs::symlink_metadata(&target).map_err(copy_error)?.is_file()
                    && same_bytes(input, &target).map_err(copy_error)?
                {
                    return Ok(reference);
                }
            }
            Err(error) => return Err(copy_error(error)),
        }
        number += 1;
    }
}

pub(super) fn same_bytes(input: &Path, target: &Path) -> io::Result<bool> {
    let left = File::open(input)?;
    let right = File::open(target)?;
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    for (left, right) in BufReader::new(left)
        .bytes()
        .zip(BufReader::new(right).bytes())
    {
        if left? != right? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn copy_error(source: &Source, error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "audio_copy_failed",
        format!("cannot store {}: {error}", source.0),
        "Check that the project folder and its audio folder are writable.",
    )
}
