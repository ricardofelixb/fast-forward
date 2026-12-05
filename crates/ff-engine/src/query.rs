//! Commands that can run on an immutable project snapshot.

use std::{io, path::Path};

use anyhow::{Context, Result, bail};
use ff_core::{Command, FileError, Project, Ticks, block_catalog, factory_patches, registry};
use ff_dsp::{Measurement, Render, SAMPLE_RATE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use crate::query_wav::WavReport;
use crate::query_wav::{self, Options};

/// Audio measurement for the requested range and mix or track.
#[derive(Debug, Deserialize, Serialize)]
pub struct MeasureReport {
    /// Track ID or `mix`.
    pub scope: String,
    /// Start in beats.
    pub from: f64,
    /// End in beats.
    pub to: f64,
    /// Measured levels and brightness.
    #[serde(flatten)]
    pub measurement: Measurement,
}

pub(crate) fn handles(command: &Command) -> bool {
    matches!(
        command,
        Command::Commands
            | Command::Blocks
            | Command::ProjectNew { .. }
            | Command::State
            | Command::TrackList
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
        Command::Commands => json!(
            registry()
                .iter()
                .map(|spec| json!({
                    "name": spec.name, "summary": spec.summary, "example": spec.example,
                }))
                .collect::<Vec<_>>()
        ),
        Command::Blocks => json!(block_catalog()),
        Command::ProjectNew { file } => {
            create_project(Path::new(file))?;
            json!({"project": file})
        }
        Command::State => {
            let mut json = Vec::new();
            project.write_json(&mut json, Some(revision))?;
            serde_json::from_slice(&json)?
        }
        Command::TrackList => {
            let tracks: Vec<_> = project
                .tracks()
                .iter()
                .map(|track| {
                    json!({
                        "id": track.id(), "name": track.name(), "volume_db": track.volume_db(),
                        "muted": track.muted(), "notes": track.notes().len(),
                    })
                })
                .collect();
            json!({"tracks": tracks})
        }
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
            from,
            to,
            tail,
        } => {
            let from = from.unwrap_or(Ticks::ZERO);
            let render = if let Some(track) = track {
                Render::track_range(project, track, from, *to, *tail, SAMPLE_RATE)?
            } else {
                Render::range(project, from, *to, *tail, SAMPLE_RATE)
            };
            let (from, to) = render.beat_range();
            json!(MeasureReport {
                scope: track.as_deref().unwrap_or("mix").into(),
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
