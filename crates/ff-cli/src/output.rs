use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use anyhow::Result;
use ff_core::{
    Argument, CommandError, Document, Kind, Note, Outcome, ParamSpec, ParamType, Project,
};
use ff_dsp::Measurement;
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli;
use ff_engine::query::WavReport;

pub(crate) mod patches;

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

pub(crate) fn commands(json: bool) -> Result<()> {
    let groups = cli::groups();
    let mut out = io::stdout().lock();
    if json {
        let commands = groups.iter().flat_map(|(group, specs)| {
            specs.iter().map(move |spec| json!({
                "name": spec.name, "group": group, "kind": spec.kind, "undoable": spec.kind == Kind::Edit,
                "summary": spec.summary, "params": spec.params.iter().map(parameter).collect::<Vec<_>>(),
                "example": spec.example,
            }))
        }).collect::<Vec<_>>();
        serde_json::to_writer_pretty(&mut out, &json!({"commands": commands}))?;
        writeln!(out)?;
    } else {
        for specs in groups.values() {
            for spec in specs {
                let args = spec.params.iter().map(usage).collect::<String>();
                writeln!(out, "{}{args}   {}", spec.name, spec.summary)?;
            }
        }
    }
    Ok(())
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

fn usage(param: &ParamSpec) -> String {
    let label = if matches!(param.ty, ParamType::OnOff) {
        "on|off"
    } else {
        param.name
    };
    let text = match param.argument {
        Argument::Flag(value) => format!("--{} {value}", param.name),
        Argument::Switch => format!("--{}", param.name),
        Argument::Rest => format!("<{label}>..."),
        Argument::Positional if param.required => format!("<{label}>"),
        Argument::Positional => label.to_owned(),
    };
    if param.required {
        format!(" {text}")
    } else {
        format!(" [{text}]")
    }
}

pub(crate) fn tracks(project: &Project, json: bool) -> Result<()> {
    let out = io::stdout().lock();
    if json {
        let tracks = project
            .tracks()
            .iter()
            .map(|track| {
                json!({
                    "id": track.id(), "name": track.name(), "volume_db": track.volume_db(),
                    "muted": track.muted(), "notes": track.notes().len(),
                })
            })
            .collect::<Vec<_>>();
        return write_json(out, &json!({"tracks": tracks}));
    }
    rows(
        out,
        project.tracks().iter().map(|track| {
            [
                track.id().to_owned(),
                track.name().to_owned(),
                format!("{:.1} dB", track.volume_db()),
                format!(
                    "{} notes{}",
                    track.notes().len(),
                    if track.muted() { " (muted)" } else { "" }
                ),
            ]
        }),
    )
}

pub(crate) fn notes<'a>(notes: impl Iterator<Item = &'a Note>, json: bool) -> Result<()> {
    let out = io::stdout().lock();
    if json {
        return write_json(out, &json!({"notes": notes.collect::<Vec<_>>()}));
    }
    rows(
        out,
        notes.map(|note| {
            [
                note.id().to_owned(),
                note.pitch().midi().to_string(),
                note.start().beats().to_string(),
                note.length().beats().to_string(),
                note.vel().to_string(),
            ]
        }),
    )
}

fn rows<const N: usize>(
    mut out: impl Write,
    rows: impl Iterator<Item = [String; N]>,
) -> Result<()> {
    let rows: Vec<_> = rows.collect();
    let mut widths = [0; N];
    for row in &rows {
        for (cell, width) in row.iter().zip(&mut widths) {
            *width = (*width).max(cell.chars().count());
        }
    }
    for row in &rows {
        for (index, (cell, width)) in row.iter().zip(widths).enumerate() {
            if index + 1 == N {
                writeln!(out, "{cell}")?;
            } else {
                write!(out, "{cell:width$}  ")?;
            }
        }
    }
    Ok(())
}

pub(crate) fn exported(file: &str, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, &json!({"file": file}));
    }
    writeln!(out, "Exported patch to {file}.")?;
    Ok(())
}

pub(crate) fn rendered(report: &WavReport, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, report);
    }
    let peak = report
        .peak_dbfs
        .map_or_else(|| "silence".into(), |db| format!("{db:.1} dBFS"));
    let encoding = if report.bits == "32f" {
        "32-bit float".into()
    } else {
        format!("{}-bit PCM", report.bits)
    };
    writeln!(
        out,
        "Rendered {}: {:.3} s, {} Hz, {encoding}, peak {peak}, {} clipped samples.",
        report.file, report.duration_s, report.rate, report.clipped_samples
    )?;
    Ok(())
}

pub(crate) fn measured(
    measurement: &Measurement,
    scope: &str,
    (from, to): (f64, f64),
    json: bool,
) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        #[derive(Serialize)]
        struct Report<'a> {
            scope: &'a str,
            from: f64,
            to: f64,
            #[serde(flatten)]
            measurement: &'a Measurement,
        }
        return write_json(
            out,
            &Report {
                scope,
                from,
                to,
                measurement,
            },
        );
    }
    if measurement.silent {
        writeln!(out, "silent")?;
        return Ok(());
    }
    let level = |value: Option<f64>, precision: usize, unit: &str| {
        value.map_or_else(|| "n/a".into(), |v| format!("{v:.precision$} {unit}"))
    };
    let clipped = if measurement.clipped_samples == 0 {
        "no".into()
    } else {
        measurement.clipped_samples.to_string()
    };
    rows(
        out,
        [
            [
                "duration".into(),
                format!("{:.2} s", measurement.duration_s),
            ],
            ["peak".into(), level(measurement.peak_dbfs, 1, "dBFS")],
            ["rms".into(), level(measurement.rms_dbfs, 1, "dBFS")],
            ["loudness".into(), level(measurement.lufs, 1, "LUFS")],
            ["centroid".into(), level(measurement.centroid_hz, 0, "Hz")],
            ["clipped".into(), clipped],
        ]
        .into_iter(),
    )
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
