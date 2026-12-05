use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use anyhow::Result;
use ff_core::{CommandError, Document, Outcome};
use serde::Serialize;
use serde_json::json;

fn write_json(mut out: impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut out, value)?;
    out.write_all(b"\n")?;
    Ok(())
}

pub(crate) fn created(path: &Path, json: bool) -> Result<()> {
    let path = path.display();
    let mut out = io::stdout().lock();
    if json {
        write_json(out, &json!({"project": path.to_string()}))
    } else {
        writeln!(out, "Created {path}.")?;
        Ok(())
    }
}

#[warn(clippy::wildcard_enum_match_arm)]
pub(crate) fn edited(outcome: &Outcome, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, outcome);
    }
    match outcome {
        Outcome::Track { track } => writeln!(out, "Added track {track}."),
        Outcome::Note { note } => writeln!(out, "Added note {note}."),
        Outcome::Tempo { tempo } => writeln!(out, "Tempo set to {tempo} BPM."),
        Outcome::Changed { command } => writeln!(out, "Applied {command}."),
        Outcome::Batch { applied } => writeln!(out, "Applied {applied} edits."),
    }?;
    Ok(())
}

pub(crate) fn state(document: &Document, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    let project = document.project();
    if json {
        project.write_json(out, Some(document.revision()))?;
        return Ok(());
    }
    writeln!(out, "{} at {} BPM", project.name(), project.tempo())?;
    for track in project.tracks() {
        writeln!(
            out,
            "{} ({}): {} notes",
            track.id(),
            track.name(),
            track.notes().len()
        )?;
    }
    Ok(())
}

pub(crate) fn rendered(path: &Path, duration: f64, peak: f32, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    let path = path.display();
    if json {
        write_json(
            out,
            &json!({"path": path.to_string(), "duration": duration, "peak": peak}),
        )
    } else {
        writeln!(out, "Rendered {path}: {duration:.3} s, peak {peak:.3}.")?;
        Ok(())
    }
}

pub(crate) fn failure(error: &anyhow::Error, json: bool) -> ExitCode {
    let mut out = io::stderr().lock();
    if json {
        let data = error.downcast_ref::<CommandError>().map_or_else(
            || json!({"error":{"code":"cli_error","message":format!("{error:#}"),"hint":"Use --help for command usage."}}),
            |err| json!({"error":err}),
        );
        drop(write_json(out, &data));
    } else {
        drop(writeln!(out, "error: {error:#}"));
    }
    ExitCode::FAILURE
}

pub(crate) fn clap(error: &clap::Error, json: bool) -> ExitCode {
    if !error.use_stderr() {
        return if write!(io::stdout().lock(), "{error}").is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if json {
        return failure(
            &anyhow::anyhow!(error.to_string().trim_end().to_owned()),
            true,
        );
    }
    drop(write!(io::stderr().lock(), "{error}"));
    ExitCode::FAILURE
}
