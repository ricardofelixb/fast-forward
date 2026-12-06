//! Commands that can run on an immutable project snapshot.

use std::{io, path::Path};

use anyhow::{Context, Result, bail};
use ff_core::{
    Command, CommandError, FileError, Kind, ParamSpec, ParamType, Project, Ticks, block_catalog,
    factory_patches, registry,
};
use ff_dsp::{Measurement, MeterReading, Render, SAMPLE_RATE, StripLevel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use crate::query_wav::WavReport;
use crate::{
    media,
    query_wav::{self, Options},
};

/// Audio measurement for the requested range and mix, track or return.
#[derive(Debug, Deserialize, Serialize)]
pub struct MeasureReport {
    /// Track ID, return ID or `mix`.
    pub scope: String,
    /// Start in beats.
    pub from: f64,
    /// End in beats.
    pub to: f64,
    /// Measured levels and brightness.
    #[serde(flatten)]
    pub measurement: Measurement,
}

fn mixer(project: &Project) -> Value {
    let tracks: Vec<_> = project
        .tracks()
        .iter()
        .map(|track| {
            json!({
                "id": track.id(), "name": track.name(), "volume_db": track.volume_db(),
                "pan": track.pan(), "muted": track.muted(), "soloed": track.soloed(),
                "audible": project.audible(track), "sends": track.sends(),
            })
        })
        .collect();
    json!({"master": project.master(), "tracks": tracks, "returns": project.returns()})
}

pub(crate) fn meters(reading: &MeterReading) -> Value {
    let round = |db: f64| (db * 10.0).round() / 10.0;
    let dbfs = |peak: f32| (peak > 0.0).then(|| round(20.0 * f64::from(peak).log10()));
    let levels = |strip: &StripLevel| {
        json!({
            "peak_dbfs": dbfs(strip.left.max(strip.right)),
            "left_dbfs": dbfs(strip.left),
            "right_dbfs": dbfs(strip.right),
        })
    };
    let strips: Vec<_> = reading
        .strips
        .iter()
        .map(|strip| {
            let mut row = levels(strip);
            row["id"] = json!(strip.id);
            row
        })
        .collect();
    let mut master = levels(&reading.master);
    master["reduction_db"] = json!(round(f64::from(reading.reduction_db)));
    json!({"strips": strips, "master": master})
}

pub(crate) fn handles(command: &Command) -> bool {
    matches!(
        command,
        Command::Commands
            | Command::Blocks
            | Command::AudioInfo { .. }
            | Command::ProjectNew { .. }
            | Command::State
            | Command::Mixer
            | Command::TrackList
            | Command::ClipList { .. }
            | Command::NoteList { .. }
            | Command::PatchList
            | Command::PatchShow { .. }
            | Command::PatchExport { .. }
            | Command::Measure { .. }
            | Command::Render { .. }
    )
}

/// Executes a query, export or render without mutating the project.
///
/// # Errors
/// Returns an error for invalid arguments, unsupported commands or failed I/O.
pub fn execute(
    project: &Project,
    path: Option<&Path>,
    revision: u64,
    command: &Command,
) -> Result<Value> {
    Ok(match command {
        Command::Commands => command_catalog(),
        Command::Blocks => json!(block_catalog()),
        Command::AudioInfo { file } => audio_info(Path::new(file))?,
        Command::ProjectNew { file } => {
            create_project(Path::new(file))?;
            json!({"project": file})
        }
        Command::State => {
            let mut json = Vec::new();
            project.write_json(&mut json, Some(revision))?;
            serde_json::from_slice(&json)?
        }
        Command::Mixer => mixer(project),
        Command::TrackList => {
            let tracks: Vec<_> = project
                .tracks()
                .iter()
                .map(|track| {
                    json!({
                        "id": track.id(), "name": track.name(), "kind": track.kind(), "volume_db": track.volume_db(),
                        "muted": track.muted(), "pan": track.pan(), "soloed": track.soloed(),
                        "audible": project.audible(track), "clips": track.clips().len(), "notes": track.note_count(),
                    })
                })
                .collect();
            json!({"tracks": tracks})
        }
        Command::ClipList { track } => clip_list(project, track.as_deref())?,
        Command::NoteList { track, from, to } => {
            json!({"notes": project.notes_in(track, *from, *to)?.collect::<Vec<_>>()})
        }
        Command::PatchList => patch_list(project),
        Command::PatchShow { patch } => json!(project.patch(patch)?),
        Command::PatchExport { patch, file } => {
            project
                .patch(patch)?
                .export(Path::new(file))
                .with_context(|| format!("could not export patch to {file}"))?;
            json!({"file": file})
        }
        Command::Measure {
            track,
            ret,
            from,
            to,
            tail,
        } => {
            command.validate()?;
            let from = from.unwrap_or(Ticks::ZERO);
            let (scope, render) = match (track, ret) {
                (Some(track), _) => (
                    track.as_str(),
                    Render::track_range(project, track, from, *to, *tail, SAMPLE_RATE)?,
                ),
                (_, Some(ret)) => (
                    ret.as_str(),
                    Render::return_range(project, ret, from, *to, *tail, SAMPLE_RATE)?,
                ),
                _ => ("mix", Render::range(project, from, *to, *tail, SAMPLE_RATE)),
            };
            let (from, to) = render.beat_range();
            json!(MeasureReport {
                scope: scope.into(),
                from,
                to,
                measurement: render.measure()
            })
        }
        Command::Render {
            file,
            from,
            to,
            tail,
            rate,
            bits,
        } => {
            let output = Path::new(file);
            if output
                .canonicalize()
                .is_ok_and(|dest| path.and_then(|source| source.canonicalize().ok()) == Some(dest))
            {
                bail!("the WAV path must not be the project file.");
            }
            let report = query_wav::render(
                project,
                output,
                Options {
                    from: from.unwrap_or(Ticks::ZERO),
                    to: *to,
                    tail: *tail,
                    rate: rate.parse()?,
                    bits: bits.clone(),
                },
            )
            .with_context(|| format!("could not render {file}"))?;
            json!(report)
        }
        other => bail!("{} does not run on a project snapshot.", other.spec().name),
    })
}

/// Reports native audio metadata without requiring a project.
///
/// # Errors
/// Returns an error if the audio file cannot be read or is unsupported.
pub fn audio_info(file: &Path) -> Result<Value> {
    Ok(json!(media::probe(file).map_err(CommandError::from)?))
}

fn clip_list(project: &Project, track: Option<&str>) -> Result<Value> {
    if let Some(id) = track {
        project.track(id)?;
    }
    let clips = project
        .tracks()
        .iter()
        .filter(|item| track.is_none_or(|id| id == item.id()))
        .flat_map(|track| {
            track.clips().iter().map(|clip| {
                let mut row = json!({
                    "id": clip.id(), "track": track.id(), "start": clip.start().beats(),
                    "length": clip.length().beats(), "loops": clip.loops(),
                    "end": clip.end().beats(), "notes": clip.notes().len(),
                });
                if let Some(audio) = clip.audio() {
                    row["file"] = json!(audio.file());
                    row["offset"] = json!(audio.offset());
                    row["gain_db"] = json!(audio.gain_db());
                }
                row
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"clips": clips}))
}

/// Command syntax, parameters and examples for text clients.
pub fn command_catalog() -> Value {
    let mut specs = registry().iter().collect::<Vec<_>>();
    specs.sort_by_key(|spec| spec.parts().0);
    let commands = specs
        .into_iter()
        .map(|spec| {
            json!({
                "name": spec.name, "group": spec.parts().0, "kind": spec.kind,
                "undoable": spec.kind == Kind::Edit, "summary": spec.summary,
                "params": spec.params.iter().map(parameter).collect::<Vec<_>>(),
                "example": spec.example, "needs_app": spec.needs_app(),
            })
        })
        .collect::<Vec<_>>();
    json!({"commands": commands})
}

fn parameter(param: &ParamSpec) -> Value {
    let ty = json!(param.ty);
    json!({
        "name": param.name, "type": ty["type"], "required": param.required, "default": param.default,
        "min": ty["min"], "max": ty["max"], "help": param.help,
        "unit": if matches!(param.ty, ParamType::Beats) { json!("beats") } else { ty["unit"].clone() },
        "values": if matches!(param.ty, ParamType::OnOff) { json!(["on", "off"]) } else { ty["values"].clone() },
    })
}

/// Creates a blank project on disk without replacing an existing file.
///
/// # Errors
/// Returns an error for an invalid filename or if the project cannot be saved.
pub fn create_project(file: &Path) -> Result<()> {
    let stem = file
        .file_stem()
        .context("pass a project filename.")?
        .to_string_lossy();
    match Project::new(stem).save_new(file) {
        Err(FileError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            bail!("project already exists: {}.", file.display());
        }
        result => result.with_context(|| format!("could not create {}", file.display())),
    }
}

fn patch_list(project: &Project) -> Value {
    let patches: Vec<_> = factory_patches()
        .iter()
        .map(|patch| (patch, true))
        .chain(
            project
                .patches()
                .iter()
                .map(|patch| (patch.as_ref(), false)),
        )
        .map(|(patch, factory)| {
            let tracks: Vec<_> = project
                .tracks()
                .iter()
                .filter(|t| t.patch() == patch.name())
                .map(|t| t.id())
                .collect();
            json!({"name": patch.name(), "factory": factory, "tracks": tracks})
        })
        .collect();
    json!({"patches": patches})
}
