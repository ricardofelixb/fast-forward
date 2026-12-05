//! The `ff` command line for Fast Forward.
#![forbid(unsafe_code)]
#![warn(clippy::wildcard_enum_match_arm)]

mod cli;
mod output;
mod wav;

use std::{
    env,
    io::{self, BufRead},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail};
use clap::ArgMatches;
use ff_core::{Command, Document, FileError, Outcome, Project, Ticks};
use ff_dsp::{Render, SAMPLE_RATE};
use serde_json::Value;

fn run(matches: &ArgMatches, json: bool) -> Result<()> {
    let project_path = || {
        matches
            .get_one::<PathBuf>("project")
            .context("no project. Pass -p FILE.")
    };
    let open = || load(project_path()?);
    let open_for_patch_query = || {
        matches
            .get_one::<PathBuf>("project")
            .map_or_else(|| Ok(Document::new(Project::new(""))), |file| load(file))
    };
    match cli::operation(matches)? {
        Command::ProjectNew { file } => create(Path::new(&file), json),
        Command::Commands => output::commands(json),
        Command::Undo
        | Command::Redo
        | Command::Save { .. }
        | Command::Open { .. }
        | Command::Quit { .. }
        | Command::Status
        | Command::Serve { .. } => {
            bail!("live session routing is not available.")
        }
        Command::Blocks => output::patches::blocks(json),
        Command::PatchList => output::patches::list(open_for_patch_query()?.project(), json),
        Command::PatchShow { patch } => {
            output::patches::show(open_for_patch_query()?.project().patch(&patch)?, json)
        }
        Command::PatchExport { patch, file } => {
            let document = open_for_patch_query()?;
            document
                .project()
                .patch(&patch)?
                .export(Path::new(&file))
                .with_context(|| format!("could not export patch to {file}"))?;
            output::exported(&file, json)
        }
        Command::State => output::state(&open()?, json),
        Command::TrackList => output::tracks(open()?.project(), json),
        Command::NoteList { track, from, to } => {
            let document = open()?;
            output::notes(document.project().notes_in(&track, from, to)?, json)
        }
        Command::Measure {
            track,
            from,
            to,
            tail,
        } => measure(
            open()?.project(),
            track.as_deref(),
            from.unwrap_or(Ticks::ZERO),
            to,
            tail,
            json,
        ),
        Command::Render {
            file,
            from,
            to,
            tail,
            rate,
            bits,
        } => render(
            project_path()?,
            open()?.project(),
            Path::new(&file),
            wav::Options {
                from: from.unwrap_or(Ticks::ZERO),
                to,
                tail,
                rate: rate.parse()?,
                bits,
            },
            json,
        ),
        Command::Batch => {
            let mut document = open()?;
            let outcome = document.execute_numbered_batch(read_batch(io::stdin().lock())?)?;
            save(project_path()?, &document, &outcome, json)
        }
        edit @ (Command::TrackAdd { .. }
        | Command::TrackPatch { .. }
        | Command::PatchNew { .. }
        | Command::PatchImport { .. }
        | Command::PatchRemove { .. }
        | Command::PatchRename { .. }
        | Command::BlockAdd { .. }
        | Command::BlockRemove { .. }
        | Command::BlockSet { .. }
        | Command::CableAdd { .. }
        | Command::CableRemove { .. }
        | Command::TrackRemove { .. }
        | Command::TrackRename { .. }
        | Command::TrackVolume { .. }
        | Command::TrackMute { .. }
        | Command::NoteAdd { .. }
        | Command::NoteSet { .. }
        | Command::NoteRemove { .. }
        | Command::NoteClear { .. }
        | Command::LoopSet { .. }
        | Command::LoopOn
        | Command::LoopOff
        | Command::TempoSet { .. }) => {
            let mut document = open()?;
            let outcome = document.execute(edit)?;
            save(project_path()?, &document, &outcome, json)
        }
    }
}

fn load(file: &Path) -> Result<Document> {
    Project::load(file)
        .map(Document::new)
        .with_context(|| format!("could not load {}", file.display()))
}

fn save(file: &Path, document: &Document, outcome: &Outcome, json: bool) -> Result<()> {
    if document.revision() > 0 {
        document
            .project()
            .save(file)
            .with_context(|| format!("could not save {}", file.display()))?;
    }
    output::edited(outcome, json)
}

fn read_batch(input: impl BufRead) -> Result<Vec<(usize, Command)>> {
    let mut cmds = Vec::new();
    for (index, line) in input.lines().enumerate() {
        let number = index + 1;
        let line = line.with_context(|| format!("could not read line {number}"))?;
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let value: Value =
            serde_json::from_str(text).with_context(|| format!("line {number}: invalid JSON"))?;
        let name = value
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("batch")
            .to_owned();
        let cmd = Command::parse_wire(value).map_err(|error| error.at_line(number, &name))?;
        cmds.push((number, cmd));
    }
    Ok(cmds)
}

fn create(file: &Path, json: bool) -> Result<()> {
    let stem = file
        .file_stem()
        .context("pass a project filename.")?
        .to_string_lossy();
    match Project::new(stem).save_new(file) {
        Err(FileError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            bail!("project already exists: {}.", file.display());
        }
        result => result.with_context(|| format!("could not create {}", file.display()))?,
    }
    output::created(file, json)
}

fn render(
    file: &Path,
    project: &Project,
    out: &Path,
    opts: wav::Options,
    json: bool,
) -> Result<()> {
    if out
        .canonicalize()
        .is_ok_and(|dest| file.canonicalize().is_ok_and(|source| dest == source))
    {
        bail!("the WAV path must not be the project file.");
    }
    let report = wav::render(project, out, opts)
        .with_context(|| format!("could not render {}", out.display()))?;
    output::rendered(&report, json)
}

fn measure(
    project: &Project,
    track: Option<&str>,
    from: Ticks,
    to: Option<Ticks>,
    tail: Option<f64>,
    json: bool,
) -> Result<()> {
    let render = if let Some(track) = track {
        Render::track_range(project, track, from, to, tail, SAMPLE_RATE)?
    } else {
        Render::range(project, from, to, tail, SAMPLE_RATE)
    };
    let range = render.beat_range();
    output::measured(&render.measure(), track.unwrap_or("mix"), range, json)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    match cli::build().try_get_matches_from(&args) {
        Ok(matches) => {
            let json = matches.get_flag("json");
            match run(&matches, json) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => output::failure(&error, json),
            }
        }
        Err(error) => {
            let json = args
                .iter()
                .skip(1)
                .take_while(|arg| *arg != "--")
                .any(|arg| arg == "--json");
            output::clap(&error, json)
        }
    }
}
