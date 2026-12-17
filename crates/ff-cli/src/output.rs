use std::{
    io::{self, Write},
    num::NonZeroU16,
    path::Path,
    process::ExitCode,
};

use anyhow::{Context, Result};
use ff_core::{
    Argument, CommandSpec, Note, ParamSpec, Project, Send, Ticks, TrackKind, shift_label,
};
use ff_engine::{
    AbStatus, HumMode, HumStatus, RequestError, Status,
    audio::AudioStatus,
    input::{InputDevice, InputStatus},
    media::AudioInfo,
    midi::MidiPortStatus,
    query::{
        AudioMeasureReport, ClashReport, Comparison, Louder, MeasureReport, Measurement, Source,
        SpectrumReport, TempoReport, WavReport, command_catalog, overview::Overview,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    cli,
    route::ableton::Loss,
    skill::{self, install::ClaudeLink},
};

pub(crate) mod controller;
mod listen;
pub(crate) mod patches;

fn write_json(mut out: impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut out, value)?;
    out.write_all(b"\n")?;
    Ok(())
}

pub(crate) fn generation_models(json: bool) -> Result<()> {
    let model = &ff_generate::STABLE_AUDIO_3_MEDIUM;
    let mut out = io::stdout().lock();
    if json {
        return write_json(
            out,
            &json!({"models": [{"id": model.id, "name": model.name,
                "license": model.license, "max_seconds": model.max_seconds}]}),
        );
    }
    writeln!(
        out,
        "{}: {} (up to {} seconds)\n{}",
        model.id, model.name, model.max_seconds, model.license
    )?;
    Ok(())
}

pub(crate) fn generation_models_dir(dir: &ff_generate::ModelsDir, json: bool) -> Result<()> {
    let exists = dir.path.is_dir();
    let mut out = io::stdout().lock();
    if json {
        let path = dir
            .path
            .to_str()
            .context("the models directory must be UTF-8")?;
        return write_json(
            out,
            &json!({"path": path, "configured": dir.configured, "exists": exists}),
        );
    }
    let source = if dir.configured {
        "configured"
    } else {
        "default"
    };
    let state = if exists { "exists" } else { "missing" };
    writeln!(out, "{} ({source}, {state})", dir.path.display())?;
    Ok(())
}

pub(crate) fn generation_progress() -> impl FnMut(ff_generate::Progress<'_>) {
    use ff_generate::{Download, Progress};

    let mut last = 0;
    move |event| {
        let mut err = io::stderr().lock();
        match event {
            Progress::Download(Download::License(license)) => drop(writeln!(err, "{license}")),
            Progress::Download(Download::Bytes(file, bytes)) => {
                let step = bytes * 10 / file.bytes;
                if bytes == 0 || step != last {
                    drop(writeln!(
                        err,
                        "Downloading {}: {bytes}/{} bytes",
                        file.path, file.bytes
                    ));
                    last = step;
                }
            }
            Progress::CpuFallback(error) => {
                drop(writeln!(err, "CUDA failed; retrying on CPU: {error:#}"));
            }
        }
    }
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

pub(crate) fn already_running(pid: u32, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        write_json(out, &json!({"pid": pid}))
    } else {
        writeln!(out, "Fast Forward is already running (pid {pid}).")?;
        Ok(())
    }
}

#[cfg(feature = "ui")]
pub(crate) fn launcher_installed(
    desktop: &Path,
    icon: &Path,
    mime: &Path,
    exe: &str,
    missing: &[&str],
    json: bool,
) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(
            out,
            &json!({"desktop": desktop.display().to_string(), "icon": icon.display().to_string(),
                "mime": mime.display().to_string(), "exec": exe, "missing_tools": missing}),
        );
    }
    for path in [icon, mime, desktop] {
        writeln!(out, "Installed {}", path.display())?;
    }
    launcher_cache_warnings(&mut out, missing)?;
    writeln!(out, "Fast Forward is in the app launcher.")?;
    Ok(())
}

#[cfg(feature = "ui")]
pub(crate) fn launcher_removed(removed: bool, missing: &[&str], json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, &json!({"removed": removed, "missing_tools": missing}));
    }
    if removed {
        writeln!(
            out,
            "Removed the Fast Forward launcher entry and song file type."
        )?;
    } else {
        writeln!(out, "No launcher entry is installed.")?;
    }
    launcher_cache_warnings(out, missing)
}

#[cfg(feature = "ui")]
fn launcher_cache_warnings(mut out: impl Write, missing: &[&str]) -> Result<()> {
    for tool in missing {
        writeln!(out, "Skipped cache refresh: {tool} not found.")?;
    }
    Ok(())
}

pub(crate) fn listening(socket: &Path) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "listening {}", socket.display())?;
    out.flush()?;
    Ok(())
}

pub(crate) fn result(command: &str, mut data: Value, json: bool) -> Result<()> {
    if matches!(command, "patch list" | "patch show")
        || (matches!(command, "play" | "record") && !json)
    {
        write_warnings(&mut data)?;
    }
    match command {
        "state" => {
            let revision = data["revision"]
                .as_u64()
                .context("missing state revision")?;
            state(&serde_json::from_value(data)?, revision, json)
        }
        "patch show" => patches::show(data, json),
        "measure" => measured(&serde_json::from_value(data)?, json),
        "spectrum" => spectrum(&serde_json::from_value(data)?, json),
        "render" => rendered(&serde_json::from_value(data)?, json),
        "listen" => listen::report(data, json),
        "status" => status(&serde_json::from_value(data)?, json),
        _ if json => write_json(io::stdout().lock(), &data),
        "ab start" | "ab switch" | "ab match" | "ab status" | "ab keep" | "ab discard" => {
            ab_result(command, data)
        }
        "clash" => clash(&serde_json::from_value(data)?),
        "overview" => overview(&serde_json::from_value(data)?),
        "audio info" => audio_info(&serde_json::from_value(data)?),
        "audio measure" => audio_measured(&serde_json::from_value(data)?),
        "audio tempo" => audio_tempo(&serde_json::from_value(data)?),
        "audio scale" => audio_scale(&data),
        "audio fundamental" | "tune detect" | "tune set" => pitch_result(command, &data),
        "audio compare" => audio_comparison(&serde_json::from_value(data)?),
        "audio buffer" => audio_buffer(&serde_json::from_value(data)?),
        "audio import" => audio_import(&data),
        "generate" if data["clip"].is_string() => audio_import(&data),
        "generate" => {
            let file = data["file"]
                .as_str()
                .context("missing generated filename")?;
            let seconds = data["seconds"]
                .as_f64()
                .context("missing generated duration")?;
            writeln!(io::stdout().lock(), "Generated {file} ({seconds:.3} s).")?;
            Ok(())
        }
        "audio list" => audio_list(&data),
        "input list" => input_devices(&serde_json::from_value::<Vec<InputDevice>>(data)?),
        "input select" | "input off" | "input status" => {
            input_status(&serde_json::from_value(data)?)
        }
        "cue enable" | "cue disable" | "cue list" => listen::cues(io::stdout().lock(), &data),
        "hum enable" | "hum disable" | "hum status" => hum_result(data),
        "automation set" | "automation remove" | "automation clear" | "automation move"
        | "automation enable" => automation_edit(&data),
        "automation list" => automation_list(&data),
        "automation targets" => automation_targets(&data),
        "scale check" => scale_checked(&data),
        "scale detect" | "scale report" => scale_summary(&data),
        "scale fix" => scale_fixed(&data),
        "scale match" => scale_matched(&data),
        "sample set" => sample_set(&data),
        "save" if let Some(copied @ 1..) = data["copied"].as_u64() => saved(&data, copied),
        "note list" => list_notes(&serde_json::from_value::<Vec<Note>>(data["notes"].take())?),
        "clip list" => list_clips(data["clips"].take()),
        "track list" => tracks(data["tracks"].take()),
        "track insert list" => inserts(&data),
        "mixer" => mixer(data),
        "meters" => meters(&data),
        "midi list" => midi_ports(&serde_json::from_value::<Vec<MidiPortStatus>>(data)?),
        "patch list" => patches::list(data["patches"].take()),
        "plugin param list" | "plugin param get" | "plugin param set" => plugin_params(&data),
        "plugin preset list" => plugin_presets(&data),
        "plugin preset load" => plugin_preset_loaded(&data),
        folder if folder.starts_with("plugin preset folder") => preset_folders(folder, &data),
        "plugin show" => plugin_opened(&data),
        "plugin info" => plugin_info(&data),
        "kit list" => patches::kits(data["kits"].take(), true),
        "kit show" => patches::kits(data, false),
        "patch export" | "kit export" => {
            let file = data["file"].as_str().context("missing export filename")?;
            let sound = if command == "kit export" {
                "kit"
            } else {
                "patch"
            };
            writeln!(io::stdout().lock(), "Exported {sound} to {file}.")?;
            Ok(())
        }
        "patch audition" | "kit audition" => {
            let field = if command == "kit audition" {
                "kit"
            } else {
                "patch"
            };
            let name = data[field].as_str().context("missing audition name")?;
            writeln!(io::stdout().lock(), "Playing {name}.")?;
            Ok(())
        }
        _ => edited(&data),
    }
}

fn hum_result(data: Value) -> Result<()> {
    write_hum_status(io::stdout().lock(), &serde_json::from_value(data)?)?;
    Ok(())
}

fn pitch_result(command: &str, data: &Value) -> Result<()> {
    writeln!(
        io::stdout().lock(),
        "{}",
        ff_engine::query::pitch_summary(command, data)
    )?;
    Ok(())
}

fn audio_buffer(audio: &AudioStatus) -> Result<()> {
    let frames = audio
        .buffer
        .context("the new stream did not report a buffer size")?;
    writeln!(
        io::stdout().lock(),
        "Output buffer: {frames} frames at {} Hz.",
        audio.rate
    )?;
    Ok(())
}

fn write_warnings(data: &mut Value) -> io::Result<()> {
    if let Some(Value::Array(warnings)) =
        data.as_object_mut().and_then(|row| row.remove("warnings"))
    {
        let mut err = io::stderr().lock();
        for warning in warnings.iter().filter_map(Value::as_str) {
            writeln!(err, "warning: {warning}")?;
        }
    }
    Ok(())
}

fn plugin_opened(data: &Value) -> Result<()> {
    let target = data["target"]
        .as_str()
        .or_else(|| data["track"].as_str())
        .context("missing editor target ID")?;
    writeln!(io::stdout().lock(), "Opened plugin editor for {target}.")?;
    Ok(())
}

fn plugin_info(data: &Value) -> Result<()> {
    let target = data["target"]
        .as_str()
        .context("missing plugin target ID")?;
    let name = data["name"].as_str().context("missing plugin name")?;
    let frames = data["latency_frames"]
        .as_u64()
        .context("missing plugin latency")?
        + data["buffer_frames"]
            .as_u64()
            .context("missing plugin buffer size")?;
    let ms = data["latency_ms"]
        .as_f64()
        .context("missing total latency")?;
    writeln!(
        io::stdout().lock(),
        "{target}  {name}  latency {frames} frames ({ms:.1} ms)"
    )?;
    Ok(())
}

pub(crate) fn panned(track: &str, pan: f64) -> Result<()> {
    writeln!(io::stdout().lock(), "Panned {track} to {}.", pan_label(pan))?;
    Ok(())
}

pub(crate) fn soloed(track: &str, on: bool) -> Result<()> {
    let action = if on { "Soloed" } else { "Unsoloed" };
    writeln!(io::stdout().lock(), "{action} {track}.")?;
    Ok(())
}

pub(crate) fn master_volume(db: f64) -> Result<()> {
    writeln!(io::stdout().lock(), "Master at {db:.1} dB.")?;
    Ok(())
}

pub(crate) fn master_limiter(on: bool, gain_db: Option<f64>) -> Result<()> {
    let state = if on { "on" } else { "off" };
    let mut out = io::stdout().lock();
    if let Some(db) = gain_db {
        writeln!(out, "Limiter {state}. Input gain: {db:.1} dB.")?;
    } else {
        writeln!(out, "Limiter {state}.")?;
    }
    Ok(())
}

pub(crate) fn sent(track: &str, ret: &str, db: f64) -> Result<()> {
    writeln!(io::stdout().lock(), "Sent {track} to {ret} at {db:.1} dB.")?;
    Ok(())
}

fn pan_label(pan: f64) -> String {
    if pan == 0.0 {
        return "C".into();
    }
    let side = if pan.is_sign_negative() { 'L' } else { 'R' };
    format!("{:.0}{side}", (pan.abs() * 100.0).round())
}

fn audio_info(info: &AudioInfo) -> Result<()> {
    let format = if info.format == "ogg" {
        "Ogg Vorbis".to_owned()
    } else {
        info.format.to_ascii_uppercase()
    };
    let channels = if info.channels == 1 { "mono" } else { "stereo" };
    writeln!(
        io::stdout().lock(),
        "{}  {format}  {channels}  {} Hz  {:.2} s",
        info.file,
        info.rate,
        info.seconds
    )?;
    Ok(())
}

fn audio_tempo(report: &TempoReport) -> Result<()> {
    let mut out = io::stdout().lock();
    if let Some(bpm) = report.estimate.bpm {
        let confidence = report
            .estimate
            .confidence
            .context("missing tempo confidence")?;
        let onset = report
            .estimate
            .first_onset_s
            .context("missing first onset")?;
        let beats = report.beats.context("missing beat count")?;
        writeln!(
            out,
            "{}  {bpm:.1} BPM  confidence {confidence:.2}  first onset {onset:.3} s  {beats:.1} beats",
            report.file
        )?;
    } else {
        writeln!(out, "No steady pulse found.")?;
    }
    Ok(())
}

fn scale_summary(report: &Value) -> Result<()> {
    let text = ff_engine::query::scale_summary(report);
    Ok(io::stdout().lock().write_all(text.as_bytes())?)
}

fn audio_scale(report: &Value) -> Result<()> {
    let file = report["file"].as_str().context("missing file name")?;
    let mut out = io::stdout().lock();
    if let Some(name) = report["name"].as_str() {
        let confidence = report["confidence"]
            .as_f64()
            .context("missing key confidence")?;
        let cents = report["tuning_cents"]
            .as_i64()
            .context("missing tuning offset")?;
        writeln!(
            out,
            "{file}: {name} (confidence {confidence:.2}, tuning {cents} cents)"
        )?;
    } else {
        writeln!(out, "{file}: no key detected")?;
    }
    Ok(())
}

fn audio_comparison(report: &Comparison) -> Result<()> {
    let mut out = io::stdout().lock();
    if report.identical {
        writeln!(out, "The files are identical.")?;
        return Ok(());
    }
    for row in &report.changed {
        let level = row
            .level_change_db
            .map_or_else(|| "n/a".to_owned(), |db| format!("{} dB", compare_db(db)));
        writeln!(
            out,
            "{}–{}  level {level}  residual {} dBFS",
            row.from,
            row.to,
            compare_db(row.residual_dbfs)
        )?;
    }
    writeln!(
        out,
        "{} of {} windows changed.",
        report.changed.len(),
        report.windows
    )?;
    Ok(())
}

fn compare_db(db: f64) -> String {
    let mut text = format!("{}{:.2}", if db < 0.0 { "−" } else { "" }, db.abs());
    if text.ends_with('0') {
        text.pop();
    }
    text
}

fn sample_set(data: &Value) -> Result<()> {
    let patch = data["patch"].as_str().context("missing patch name")?;
    let block = data["block"].as_str().context("missing sampler block")?;
    let file = data["sample"]
        .as_str()
        .context("missing sample reference")?;
    writeln!(io::stdout().lock(), "Set {patch}.{block} to {file}.")?;
    Ok(())
}

fn audio_import(outcome: &Value) -> Result<()> {
    let track = outcome["track"]
        .as_str()
        .context("missing audio import track")?;
    let clip = outcome["clip"]
        .as_str()
        .context("missing audio import clip")?;
    let file = outcome["file"]
        .as_str()
        .context("missing audio import file")?;
    let seconds = outcome["seconds"]
        .as_f64()
        .context("missing audio import duration")?;
    writeln!(
        io::stdout().lock(),
        "Added clip {clip} ({file}, {seconds:.2} s) to {track}."
    )?;
    Ok(())
}

fn audio_list(data: &Value) -> Result<()> {
    let files = data["files"].as_array().context("missing audio files")?;
    let mut out = io::stdout().lock();
    for row in files {
        let file = row["file"].as_str().context("missing audio filename")?;
        let status = row["status"].as_str().context("missing audio status")?;
        let duration = row["seconds"]
            .as_f64()
            .map_or_else(|| "-".to_owned(), |seconds| format!("{seconds:.2} s"));
        let used_by = row["used_by"].as_array().context("missing audio users")?;
        let ids: Vec<_> = used_by.iter().filter_map(Value::as_str).collect();
        writeln!(out, "{file}  {status}  {duration}  {}", ids.join(", "))?;
    }
    Ok(())
}

pub(crate) fn plugins(data: &Value, kind: Option<&str>) -> Result<()> {
    #[derive(Deserialize)]
    struct PluginRow {
        id: String,
        name: String,
        vendor: String,
        kinds: Vec<String>,
    }

    let plugins = Vec::<PluginRow>::deserialize(&data["plugins"])?;
    let mut out = io::stdout().lock();
    if plugins.is_empty() {
        let noun = kind.unwrap_or("plugin");
        writeln!(out, "No CLAP {noun}s found.")?;
    }
    rows(
        out,
        plugins
            .into_iter()
            .map(|row| [row.id, row.name, row.vendor, row.kinds.join(", ")]),
    )
}

fn plugin_params(data: &Value) -> Result<()> {
    let params = if let Some(rows) = data["params"].as_array() {
        rows.as_slice()
    } else {
        std::slice::from_ref(data.get("param").context("missing plugin parameters")?)
    };
    let mut out = io::stdout().lock();
    for row in params {
        let id = row["id"].as_u64().context("missing parameter ID")?;
        let name = parameter_name(row).context("missing parameter name")?;
        let value = row["value"].as_f64().context("missing parameter value")?;
        write!(out, "{id}  {name}  {value}")?;
        if let Some(text) = row["text"].as_str() {
            write!(out, " ({text})")?;
        }
        let flags = row["flags"].as_array().context("missing parameter flags")?;
        if !flags.is_empty() {
            let flags: Vec<_> = flags.iter().filter_map(Value::as_str).collect();
            write!(out, "  {}", flags.join(", "))?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn preset_folder_changed(command: &str, data: &Value) -> Result<()> {
    let action = if command.ends_with("set") {
        "Registered"
    } else {
        "Removed"
    };
    let folder = data["folder"].as_str().context("missing preset folder")?;
    let plugin = data["plugin"].as_str().context("missing plugin")?;
    writeln!(
        io::stdout().lock(),
        "{action} preset folder {folder} for {plugin}."
    )?;
    Ok(())
}

fn preset_folders(command: &str, data: &Value) -> Result<()> {
    if command != "plugin preset folder list" {
        return preset_folder_changed(command, data);
    }
    let folders = data["folders"]
        .as_array()
        .context("missing preset folders")?;
    rows(
        io::stdout().lock(),
        folders.iter().map(|row| {
            [
                row["plugin"].as_str().unwrap_or_default().to_owned(),
                row["folder"].as_str().unwrap_or_default().to_owned(),
                if row["exists"] == true {
                    String::new()
                } else {
                    "Missing".into()
                },
            ]
        }),
    )
}

fn plugin_presets(data: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    if data["supported"] == false {
        return Ok(writeln!(
            out,
            "Plugin has no preset discovery or registered preset folder."
        )?);
    }
    if data["complete"] == false {
        return Ok(writeln!(out, "Preset index is not ready.")?);
    }
    let presets = data["presets"].as_array().context("missing presets")?;
    rows(
        out,
        presets.iter().map(|preset| {
            ["category", "name", "collection", "ref"]
                .map(|key| preset[key].as_str().unwrap_or_default().to_owned())
        }),
    )
}

fn plugin_preset_loaded(data: &Value) -> Result<()> {
    let target = data["target"].as_str().context("missing preset target")?;
    let name = data["preset"]["name"]
        .as_str()
        .context("missing preset name")?;
    writeln!(io::stdout().lock(), "Loaded preset {name} on {target}.")?;
    Ok(())
}

fn parameter_name(row: &Value) -> Option<String> {
    let name = row["name"].as_str()?;
    let module = row["module"].as_str()?;
    Some(if module.is_empty() {
        name.to_owned()
    } else {
        format!("{module}/{name}")
    })
}

fn automation_targets(data: &Value) -> Result<()> {
    let track = data["track"].as_str().context("missing automation track")?;
    let targets = data["targets"]
        .as_array()
        .context("missing automation targets")?;
    let mut out = io::stdout().lock();
    for row in targets {
        let target = row["target"]
            .as_str()
            .context("missing automation target")?;
        if let Some(reason) = row["reason"].as_str() {
            writeln!(out, "{track}  {target}  {reason}")?;
            continue;
        }
        let min = row["min"].as_f64().context("missing target minimum")?;
        let max = row["max"].as_f64().context("missing target maximum")?;
        let automated = if row["automated"] == true {
            "  automated"
        } else {
            ""
        };
        if let Some(name) = parameter_name(row) {
            let default = row["default"]
                .as_f64()
                .context("missing parameter default")?;
            let stepped = if row["stepped"] == true {
                "  stepped"
            } else {
                ""
            };
            writeln!(
                out,
                "{track}  {target}  {name}  {min} to {max}  default {default}{stepped}{automated}"
            )?;
        } else {
            let unit = row["unit"].as_str().context("missing target unit")?;
            let scale = row["scale"].as_str().context("missing target scale")?;
            let base = row["base"].as_f64().context("missing target base value")?;
            writeln!(
                out,
                "{track}  {target}  {min} to {max} {unit} ({scale})  base {base} {unit}{automated}"
            )?;
        }
    }
    Ok(())
}

fn automation_list(data: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    for track in data["tracks"]
        .as_array()
        .context("missing automation tracks")?
    {
        let id = track["id"].as_str().context("missing track ID")?;
        let name = track["name"].as_str().context("missing track name")?;
        for lane in track["lanes"].as_array().context("missing track lanes")? {
            let target = lane["target"]
                .as_str()
                .context("missing automation target")?;
            let unit = lane["unit"]
                .as_str()
                .map_or_else(String::new, |unit| format!(" {unit}"));
            let param = parameter_name(lane);
            let display_value = |value: f64| {
                if param.is_some() {
                    value.to_string()
                } else {
                    format!("{value:.1}{unit}")
                }
            };
            let value = lane["value"]
                .as_f64()
                .map_or_else(String::new, |value| format!(" = {}", display_value(value)));
            let status = match lane["status"].as_str() {
                Some("off") => " off",
                Some("unresolved") => " unresolved",
                _ => "",
            };
            let label = param
                .as_ref()
                .map_or_else(String::new, |name| format!(" ({name})"));
            writeln!(out, "{id}  {name}  {target}{label}{status}{value}")?;
            for point in lane["points"].as_array().context("missing lane points")? {
                let beat = point["beat"].as_f64().context("missing point beat")?;
                let value = point["value"].as_f64().context("missing point value")?;
                writeln!(out, "  {beat:.3}  {}", display_value(value))?;
            }
        }
    }
    Ok(())
}

fn automation_edit(data: &Value) -> Result<()> {
    let track = data["track"].as_str().context("missing automation track")?;
    let mut out = io::stdout().lock();
    if let Some(target) = data["lane"]["target"].as_str() {
        writeln!(out, "Updated {track} {target} automation.")?;
    } else {
        writeln!(out, "Cleared automation on {track}.")?;
    }
    Ok(())
}

fn saved(data: &Value, copied: u64) -> Result<()> {
    let file = data["file"]
        .as_str()
        .and_then(|file| Path::new(file).file_name())
        .context("missing save filename")?;
    let suffix = if copied == 1 { "" } else { "s" };
    writeln!(
        io::stdout().lock(),
        "Saved {} (copied {copied} audio file{suffix}).",
        file.to_string_lossy()
    )?;
    Ok(())
}

fn inserts(data: &Value) -> Result<()> {
    let track = data["track"]
        .as_str()
        .context("missing insert owner track")?;
    let inserts = data["inserts"].as_array().context("missing inserts")?;
    let mut out = io::stdout().lock();
    if inserts.is_empty() {
        writeln!(out, "No inserts on {track}.")?;
    }
    for (position, insert) in inserts.iter().enumerate() {
        let id = insert["id"].as_str().context("missing insert ID")?;
        let kind = insert["kind"].as_str().context("missing insert type")?;
        let bypassed = if insert["bypassed"] == true {
            " (bypassed)"
        } else {
            ""
        };
        write!(out, "{}. {id} {kind}", position + 1)?;
        if let Some(plugin) = insert["plugin"].as_str() {
            write!(out, " {plugin}")?;
        }
        writeln!(out, "{bypassed}")?;
    }
    Ok(())
}

fn edited(outcome: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    if let (Some(track), Some(insert)) = (outcome["track"].as_str(), outcome["insert"].as_str()) {
        writeln!(out, "Added insert {insert} to {track}.")?;
    } else if let Some(track) = outcome["track"].as_str() {
        writeln!(out, "Added track {track}.")?;
    } else if let Some(ret) = outcome["return"].as_str() {
        if let Some(effect) = outcome["effect"].as_str() {
            writeln!(out, "Added effect {effect} to {ret}.")?;
        } else {
            writeln!(out, "Added return {ret}.")?;
        }
    } else if let Some(effect) = outcome["effect"].as_str() {
        writeln!(out, "Added effect {effect} to master.")?;
    } else if let Some(note) = outcome["note"].as_str() {
        writeln!(out, "Added note {note}.")?;
    } else if let Some(notes) = outcome["notes"].as_array() {
        let ids = notes
            .iter()
            .map(|id| id.as_str().context("invalid copied note ID"))
            .collect::<Result<Vec<_>>>()?;
        let suffix = if ids.len() == 1 { "" } else { "s" };
        writeln!(out, "Copied {} note{suffix}: {}.", ids.len(), ids.join(" "))?;
    } else if let (Some(left), Some(right)) = (outcome["left"].as_str(), outcome["right"].as_str())
    {
        writeln!(out, "Split clip {left} into {left} and {right}.")?;
    } else if let Some(clip) = outcome["clip"].as_str() {
        writeln!(out, "Added clip {clip}.")?;
    } else if let Some(tempo) = outcome["tempo"].as_f64() {
        writeln!(out, "Tempo set to {tempo} BPM.")?;
    } else if let Some(scale) = outcome.get("scale") {
        scale_edited(out, scale)?;
    } else if let Some(applied) = outcome["applied"].as_u64() {
        writeln!(out, "Applied {applied} edits.")?;
    } else {
        let command = outcome["command"].as_str().context("invalid edit result")?;
        writeln!(out, "Applied {command}.")?;
    }
    Ok(())
}

fn scale_checked(data: &Value) -> Result<()> {
    #[derive(Deserialize)]
    struct OffScale {
        note: String,
        clip: String,
        pitch: String,
        down: String,
        up: String,
    }
    #[derive(Deserialize)]
    struct CheckedTrack {
        track: String,
        off_scale: Vec<OffScale>,
    }
    #[derive(Deserialize)]
    struct SkippedTrack {
        track: String,
        reason: String,
    }
    let mut out = io::stdout().lock();
    for row in Vec::<CheckedTrack>::deserialize(&data["tracks"])? {
        if row.off_scale.is_empty() {
            writeln!(out, "{}: no off-scale notes", row.track)?;
        }
        for note in row.off_scale {
            writeln!(
                out,
                "{}: {} in {}: {} (down {}, up {})",
                row.track, note.note, note.clip, note.pitch, note.down, note.up
            )?;
        }
    }
    for row in Vec::<SkippedTrack>::deserialize(&data["skipped"])? {
        writeln!(out, "{}: skipped ({})", row.track, row.reason)?;
    }
    Ok(())
}

fn scale_fixed(data: &Value) -> Result<()> {
    #[derive(Deserialize)]
    struct FixedNote {
        note: String,
        from: String,
        to: String,
    }
    let mut out = io::stdout().lock();
    for change in Vec::<FixedNote>::deserialize(&data["fixed"])? {
        writeln!(out, "{}: {} -> {}", change.note, change.from, change.to)?;
    }
    for note in Vec::<String>::deserialize(&data["kept"])? {
        writeln!(out, "{note}: already in scale")?;
    }
    Ok(())
}

fn scale_matched(data: &Value) -> Result<()> {
    let summary = ff_engine::query::scale_match_summary(data);
    writeln!(io::stdout().lock(), "{summary}")?;
    Ok(())
}

fn scale_edited(mut out: impl Write, data: &Value) -> Result<()> {
    #[derive(Deserialize)]
    struct ScaleReply {
        name: String,
        notes: Vec<String>,
    }

    if let Some(scale) = Option::<ScaleReply>::deserialize(data)? {
        writeln!(out, "Scale: {} ({})", scale.name, scale.notes.join(" "))?;
    } else {
        writeln!(out, "Scale: none")?;
    }
    Ok(())
}

fn input_devices(devices: &[InputDevice]) -> Result<()> {
    let mut out = io::stdout().lock();
    if devices.is_empty() {
        writeln!(out, "No pinned audio inputs found.")?;
    }
    for device in devices {
        writeln!(out, "{}  {}", device.id, device.name)?;
    }
    Ok(())
}

fn write_input_summary(mut out: impl Write, status: &InputStatus) -> io::Result<()> {
    write!(out, "Input: {}", status.state)?;
    if let Some(id) = &status.selected {
        write!(out, ", {id}")?;
    }
    if let Some(config) = status.config {
        let channels = if config.channels == 1 {
            "channel"
        } else {
            "channels"
        };
        write!(
            out,
            ", {} {channels}, {} Hz, {}",
            config.channels, config.sample_rate_hz, config.format
        )?;
    }
    if let Some(reason) = status.reason {
        writeln!(out, ". {reason}")
    } else {
        writeln!(out, ".")
    }
}

fn input_status(status: &InputStatus) -> Result<()> {
    let mut out = io::stdout().lock();
    write_input_summary(&mut out, status)?;
    writeln!(
        out,
        "  Capture: generation {}, dropped frames: {}, xruns: {}",
        status.generation, status.dropped_frames, status.xruns
    )?;
    for (index, peak) in status.peaks_dbfs.iter().enumerate() {
        let channel = index + 1;
        if let Some(peak) = peak {
            writeln!(out, "  Channel {channel}: {peak:.1} dBFS")?;
        } else {
            writeln!(out, "  Channel {channel}: -")?;
        }
    }
    for track in &status.tracks {
        write!(out, "  {}: ", track.track)?;
        if let Some(channel) = track.channel {
            write!(out, "channel {channel}, ")?;
        }
        write!(out, "{}", track.state)?;
        if let Some(peak) = track.peak_dbfs {
            write!(out, ", {peak:.1} dBFS")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn write_hum_status(mut out: impl Write, hum: &HumStatus) -> io::Result<()> {
    writeln!(out, "Hum: {}.", hum.mode)?;
    if let Some(reason) = hum.reason {
        writeln!(
            out,
            "  {reason} Check fast-forward input status, then run fast-forward hum enable to reattach."
        )?;
    }
    if let (Some(track), Some(device), Some(channel), Some(rate), Some(generation)) = (
        &hum.track,
        &hum.device_id,
        hum.channel,
        hum.sample_rate_hz,
        hum.generation,
    ) {
        writeln!(
            out,
            "  Route: {track}, {device}, channel {channel}, {rate} Hz, generation {generation}"
        )?;
    }
    if let Some(analysis) = hum.analysis {
        writeln!(
            out,
            "  Input: {:.1} dBFS; threshold: {:.1} dBFS; {}",
            analysis.input_dbfs, analysis.threshold_dbfs, analysis.signal
        )?;
    } else if hum.mode == HumMode::Active {
        writeln!(out, "  Waiting for input")?;
    }
    let pitch = hum
        .held_pitch
        .map_or_else(|| "none".into(), |pitch| pitch.to_string());
    let midi = if hum.exclusive_midi {
        "exclusive (keyboard muted)"
    } else {
        "not blocked by hum"
    };
    writeln!(out, "  Held pitch: {pitch}; MIDI: {midi}")?;
    writeln!(
        out,
        "  Dropped frames: {}; dropped edges: {}",
        hum.dropped_frames, hum.dropped_edges
    )
}

fn ab_result(command: &str, data: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    if data["active"] == true {
        write_ab_status(out, &serde_json::from_value(data)?)?;
    } else {
        let message = match command {
            "ab keep" => "Kept B.",
            "ab discard" => "Restored A.",
            _ => "No A/B comparison is open.",
        };
        writeln!(out, "{message}")?;
    }
    Ok(())
}

fn write_ab_status(mut out: impl Write, status: &AbStatus) -> io::Result<()> {
    writeln!(out, "A/B: {}. Auditioning {:?}.", status.title, status.side)?;
    if let Some(db) = status.match_gain_db {
        writeln!(out, "Loudness match on: {db:+.1} dB audition trim.")?;
    }
    Ok(())
}

fn status(status: &Status, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, status);
    }
    let file = status
        .project_path
        .as_deref()
        .map_or_else(|| "no file".into(), |path| path.display().to_string());
    let dirty = if status.dirty {
        ", unsaved changes"
    } else {
        ""
    };
    writeln!(
        out,
        "{} ({file}), revision {}{dirty}; {} undo, {} redo (pid {}).",
        status.name, status.revision, status.undo_depth, status.redo_depth, status.pid
    )?;
    if let Some(ab) = &status.ab {
        write_ab_status(&mut out, ab)?;
    }
    let transport = &status.transport;
    let action = if transport.playing {
        "Playing"
    } else if status.recording {
        "Counting in"
    } else {
        "Stopped"
    };
    writeln!(
        out,
        "{action} at beat {:.3}, {} BPM.",
        transport.position, transport.tempo
    )?;
    if let Some(audio) = &status.audio {
        let buffer = audio.buffer.map_or_else(
            || "unknown buffer size".to_owned(),
            |n| format!("{n}-frame buffer"),
        );
        writeln!(
            out,
            "Audio: {} ({}), {} Hz, {buffer}, {} errors.",
            audio.host, audio.device, audio.rate, audio.errors
        )?;
    } else if let Some(reason) = &status.audio_reason {
        writeln!(out, "Audio: silent ({reason}).")?;
    }
    controller::write_live(&mut out, &status.controller)?;
    write_input_summary(&mut out, &status.input)?;
    if status.hum.mode != HumMode::Off {
        write_hum_status(&mut out, &status.hum)?;
    }
    for file in &status.missing_audio {
        writeln!(out, "missing audio: {file}")?;
    }
    for error in status.plugin_errors.values() {
        writeln!(out, "{error}")?;
    }
    Ok(())
}

fn state(project: &Project, revision: u64, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        project.write_json(out, Some(revision))?;
        return Ok(());
    }
    writeln!(out, "{} at {} BPM", project.name(), project.tempo())?;
    if let Some(scale) = project.scale() {
        writeln!(out, "Scale: {scale}")?;
    }
    rows(
        out,
        project.tracks().iter().map(|track| {
            [
                track.id().to_owned(),
                track.name().to_owned(),
                format!("{} clips", track.clips().len()),
                format!("{} notes", track.note_count()),
                input_channel_label(track.input_channel()),
            ]
        }),
    )
}

pub(crate) fn ableton_imported(
    project: &Path,
    manifest: &Path,
    loss: &Loss,
    json: bool,
) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(
            out,
            &json!({"project": project, "manifest": manifest, "loss": loss}),
        );
    }
    writeln!(out, "Converted arrangement: {}", project.display())?;
    writeln!(out, "Manifest: {}", manifest.display())?;
    writeln!(
        out,
        "Media: {} missing, {} ambiguous. Instruments: {} silent.",
        loss.missing_media, loss.ambiguous_media, loss.silent_instruments
    )?;
    writeln!(
        out,
        "Automation: {} unmapped envelopes, {} approximate lanes.",
        loss.unmapped_envelopes, loss.approximate_automation_lanes
    )?;
    writeln!(
        out,
        "Mix/effects: {} unsupported, {} approximate. Other items: {} dropped, {} unsupported.",
        loss.unsupported_mix_effects,
        loss.approximate_mix_effects,
        loss.dropped_items,
        loss.unsupported_items
    )?;
    writeln!(
        out,
        "This is a conversion, not a sound match. Check the manifest by track and run fast-forward skill --reference ableton-import for repair steps."
    )?;
    Ok(())
}

pub(crate) fn commands(json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        serde_json::to_writer_pretty(&mut out, &command_catalog())?;
        writeln!(out)?;
    } else {
        for specs in cli::groups().values() {
            for spec in specs {
                writeln!(out, "{}   {}", usage(spec), spec.summary)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn skill(reference: Option<&str>, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if let Some(reference) = reference {
        let text = skill::reference(reference)?;
        if json {
            return write_json(out, &json!({"reference": reference, "text": text}));
        }
        out.write_all(text.as_bytes())?;
    } else {
        let text = skill::text();
        if json {
            return write_json(
                out,
                &json!({
                    "name": "fast-forward",
                    "version": skill::VERSION,
                    "skill": text,
                    "references": skill::reference_names().collect::<Vec<_>>(),
                }),
            );
        }
        out.write_all(text.as_bytes())?;
    }
    Ok(())
}

pub(crate) fn skill_installed(
    dir: &Path,
    files: &[String],
    changed: bool,
    claude: &ClaudeLink,
    json: bool,
) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        let claude = match claude {
            ClaudeLink::Absent => "absent",
            ClaudeLink::Kept(_) => "kept",
            ClaudeLink::Linked { .. } => "linked",
        };
        return write_json(
            out,
            &json!({
                "skill": dir.join("SKILL.md").display().to_string(),
                "files": files,
                "changed": changed,
                "claude": claude,
            }),
        );
    }
    let action = if changed {
        "Installed"
    } else {
        "Already up to date:"
    };
    writeln!(out, "{action} {}", dir.display())?;
    match claude {
        ClaudeLink::Kept(path) => {
            writeln!(out, "Left {} alone: it is not a link.", path.display())?;
        }
        ClaudeLink::Linked {
            path,
            changed: true,
        } => writeln!(out, "Linked {}", path.display())?,
        ClaudeLink::Absent | ClaudeLink::Linked { changed: false, .. } => {}
    }
    Ok(())
}

pub(crate) fn usage(spec: &CommandSpec) -> String {
    let args = spec.params.iter().map(parameter_usage).collect::<String>();
    format!("{} {}{args}", cli::NAME, spec.name)
}

fn parameter_usage(param: &ParamSpec) -> String {
    let label = cli::value_label(param);
    let text = match param.argument {
        Argument::Flag(value) => format!("--{} {value}", param.name),
        Argument::RepeatFlag(value) => return format!(" [--{} {value}]...", param.name),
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

fn midi_ports(ports: &[MidiPortStatus]) -> Result<()> {
    let mut out = io::stdout().lock();
    if ports.is_empty() {
        writeln!(out, "No MIDI input ports.")?;
    }
    for port in ports {
        let state = if port.connected {
            "connected"
        } else {
            "not connected"
        };
        writeln!(out, "{} ({state})", port.name)?;
    }
    Ok(())
}

fn tracks(data: Value) -> Result<()> {
    #[derive(Deserialize)]
    struct TrackRow {
        id: String,
        name: String,
        kind: TrackKind,
        input_channel: Option<NonZeroU16>,
        volume_db: f64,
        muted: bool,
        pan: f64,
        soloed: bool,
        clips: usize,
        notes: usize,
    }
    let tracks: Vec<TrackRow> = serde_json::from_value(data)?;
    rows(
        io::stdout().lock(),
        tracks.into_iter().map(|track| {
            [
                track.id,
                match track.kind {
                    TrackKind::Notes => track.name,
                    TrackKind::Audio => format!("{} audio", track.name),
                },
                format!("{:.1} dB", track.volume_db),
                pan_label(track.pan),
                format!("{} clips", track.clips),
                format!(
                    "{} notes{}{}",
                    track.notes,
                    if track.muted { " (muted)" } else { "" },
                    if track.soloed { " (soloed)" } else { "" },
                ),
                input_channel_label(track.input_channel),
            ]
        }),
    )
}

fn input_channel_label(channel: Option<NonZeroU16>) -> String {
    channel.map_or_else(String::new, |channel| format!("input {channel}"))
}

#[derive(Deserialize)]
struct EffectLabel {
    id: String,
    #[serde(default)]
    bypassed: bool,
}

impl EffectLabel {
    fn text(self) -> String {
        if self.bypassed {
            format!("{} (bypassed)", self.id)
        } else {
            self.id
        }
    }
}

fn mixer(data: Value) -> Result<()> {
    #[derive(Deserialize)]
    struct TrackStrip {
        id: String,
        name: String,
        volume_db: f64,
        pan: f64,
        muted: bool,
        soloed: bool,
        sends: Vec<Send>,
    }
    #[derive(Deserialize)]
    struct ReturnStrip {
        id: String,
        name: String,
        volume_db: f64,
        pan: f64,
        muted: bool,
        effects: Vec<EffectLabel>,
    }
    #[derive(Deserialize)]
    struct MasterStrip {
        volume_db: f64,
        limiter: bool,
        #[serde(default)]
        effects: Vec<EffectLabel>,
    }
    #[derive(Deserialize)]
    struct Mixer {
        master: MasterStrip,
        tracks: Vec<TrackStrip>,
        returns: Vec<ReturnStrip>,
    }
    let Mixer {
        master,
        tracks,
        returns,
    } = serde_json::from_value(data)?;
    let limiter = if master.limiter {
        "limiter on"
    } else {
        "limiter off"
    };
    let master_row = [
        "master".into(),
        String::new(),
        format!("{:.1} dB", master.volume_db),
        String::new(),
        String::new(),
        master
            .effects
            .into_iter()
            .map(EffectLabel::text)
            .chain([limiter.into()])
            .collect::<Vec<_>>()
            .join(", "),
    ];
    let tracks = tracks.into_iter().map(|track| {
        let flags = match (track.muted, track.soloed) {
            (true, true) => "M S",
            (true, false) => "M",
            (false, true) => "  S",
            (false, false) => "",
        };
        let sends = track
            .sends
            .iter()
            .map(|send| format!("{} {:.1}", send.return_id(), send.level_db()))
            .collect::<Vec<_>>()
            .join(", ");
        [
            track.id,
            track.name,
            format!("{:.1} dB", track.volume_db),
            pan_label(track.pan),
            flags.into(),
            sends,
        ]
    });
    let returns = returns.into_iter().map(|ret| {
        let effects = ret
            .effects
            .into_iter()
            .map(EffectLabel::text)
            .collect::<Vec<_>>()
            .join(", ");
        [
            ret.id,
            ret.name,
            format!("{:.1} dB", ret.volume_db),
            pan_label(ret.pan),
            if ret.muted { "M" } else { "" }.into(),
            effects,
        ]
    });
    rows(
        io::stdout().lock(),
        std::iter::once(master_row).chain(tracks).chain(returns),
    )
}

fn list_notes(notes: &[Note]) -> Result<()> {
    rows(
        io::stdout().lock(),
        notes.iter().map(|note| {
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

fn list_clips(data: Value) -> Result<()> {
    #[derive(Deserialize)]
    struct ClipRow {
        id: String,
        track: String,
        start: f64,
        length: f64,
        span: f64,
        loops: u32,
        notes: usize,
        #[serde(default)]
        muted: bool,
        file: Option<String>,
        #[serde(default)]
        pitch_cents: i32,
        fade_in: Option<f64>,
        fade_out: Option<f64>,
        curve: Option<String>,
        crossfade: Option<f64>,
        #[serde(default)]
        crossfade_active: bool,
    }
    let clips: Vec<ClipRow> = serde_json::from_value(data)?;
    rows(
        io::stdout().lock(),
        clips.into_iter().map(|clip| {
            let mut fades = [
                ("fade in", clip.fade_in),
                ("fade out", clip.fade_out),
                ("crossfade", clip.crossfade),
            ]
            .into_iter()
            .filter_map(|(label, beats)| {
                let beats = beats.filter(|&value| value > 0.0)?;
                let status = if label == "crossfade" && !clip.crossfade_active {
                    " inactive"
                } else {
                    ""
                };
                Some(format!("{label} {beats}b{status}"))
            })
            .collect::<Vec<_>>()
            .join(", ");
            if !fades.is_empty()
                && let Some(curve) = clip.curve
            {
                fades.push_str(" / ");
                fades.push_str(&curve);
            }
            [
                clip.id,
                clip.track,
                clip.start.to_string(),
                clip.length.to_string(),
                // Allow float roundoff but detect a difference of one tick (1/960 beat).
                if (clip.span - clip.length * f64::from(clip.loops)).abs() > 0.0005 {
                    format!("x{}+", clip.loops - 1)
                } else {
                    format!("x{}", clip.loops)
                },
                clip.file.map_or_else(
                    || format!("{} notes", clip.notes),
                    |file| {
                        let name = Path::new(&file)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&file);
                        if clip.pitch_cents == 0 {
                            name.to_owned()
                        } else {
                            format!("{name} {}", shift_label(clip.pitch_cents))
                        }
                    },
                ),
                fades,
                if clip.muted {
                    "muted".into()
                } else {
                    String::new()
                },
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
        if let Some(last) = row.iter().rposition(|cell| !cell.is_empty()) {
            for (cell, width) in row[..last].iter().zip(widths) {
                write!(out, "{cell:width$}  ")?;
            }
            writeln!(out, "{}", row[last])?;
        }
    }
    Ok(())
}

fn rendered(report: &WavReport, json: bool) -> Result<()> {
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

fn meters(data: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    let db = |value: &Value| {
        value
            .as_f64()
            .map_or_else(|| "-inf".into(), |db| format!("{db:.1}"))
    };
    let strips = data["strips"].as_array().context("missing meter strips")?;
    for strip in strips {
        let id = strip["id"].as_str().context("missing meter strip ID")?;
        writeln!(
            out,
            "{id}  {} dB  L {}  R {}",
            db(&strip["peak_dbfs"]),
            db(&strip["left_dbfs"]),
            db(&strip["right_dbfs"])
        )?;
    }
    let master = &data["master"];
    writeln!(
        out,
        "master  {} dB  limiter {} dB",
        db(&master["peak_dbfs"]),
        db(&master["reduction_db"])
    )?;
    Ok(())
}

fn measured(report: &MeasureReport, json: bool) -> Result<()> {
    let out = io::stdout().lock();
    if json {
        return write_json(out, report);
    }
    let scope = (report.scope.starts_with('r') || report.scope.contains(" pad "))
        .then(|| ["scope".into(), report.scope.escape_debug().to_string()]);
    measurement_rows(out, scope, &report.measurement)
}

fn bar_range(first: f64, last: f64, from: f64, to: f64) -> String {
    format!("bars {first}–{last} (beats {from}–{to})")
}

fn overview(report: &Overview) -> Result<()> {
    let mut out = io::stdout().lock();
    let level = |db: Option<f64>| db.map_or_else(|| "-inf".into(), |v| format!("{v:.1}"));
    let span = Ticks::BAR.beats();
    for section in &report.sections {
        let first = (section.start / span).floor() + 1.0;
        let last = first + section.bars as f64 - 1.0;
        writeln!(
            out,
            "{}  {}  mix {} dBFS  low {} dB",
            bar_range(first, last, section.start, section.end),
            section.reasons.join(", "),
            level(section.mix.rms_dbfs),
            level(section.mix.low_db),
        )?;
        for track in &section.tracks {
            write!(
                out,
                "  {} {} {:.1}",
                track.id,
                track.name.escape_debug(),
                track.rms_dbfs
            )?;
        }
        if !section.tracks.is_empty() {
            writeln!(out)?;
        }
        for lane in &section.automation {
            let disabled = if lane.enabled { "" } else { " (disabled)" };
            writeln!(
                out,
                "  automation {} {} {} → {}{disabled}",
                lane.track,
                lane.target.escape_debug(),
                lane.from_value,
                lane.to_value
            )?;
        }
    }
    Ok(())
}

fn spectrum(report: &SpectrumReport, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, report);
    }
    let level = |db: Option<f64>, unit| db.map_or_else(|| "-".into(), |v| format!("{v:.1} {unit}"));
    for band in &report.reading.bands {
        writeln!(
            out,
            "{:>5} Hz  {}  {}",
            band.hz,
            level(band.level_db, "dBFS"),
            level(band.relative_db, "dB"),
        )?;
    }
    Ok(())
}

fn clash(report: &ClashReport) -> Result<()> {
    fn label(source: &Source) -> &str {
        match source {
            Source::Track { track } => track,
            Source::Rest { .. } => "rest",
        }
    }

    let mut out = io::stdout().lock();
    if report.reading.ranges.is_empty() {
        writeln!(out, "No clashes")?;
    }
    let (a, b) = (label(&report.a), label(&report.b));
    for range in &report.reading.ranges {
        let louder = match range.louder {
            Louder::A => a,
            Louder::B => b,
            Louder::Even => "even",
        };
        writeln!(
            out,
            "{:.0}–{:.0} Hz  centre {:.0} Hz  Q {:.1}  overlap {:.0}%  {a} {:.1} dBFS  {b} {:.1} dBFS  louder {louder}",
            range.low_hz,
            range.high_hz,
            range.centre_hz,
            range.q,
            100.0 * range.overlap,
            range.a_db,
            range.b_db,
        )?;
    }
    Ok(())
}

fn audio_measured(report: &AudioMeasureReport) -> Result<()> {
    measurement_rows(
        io::stdout().lock(),
        [
            ["file".into(), report.file.clone()],
            ["rate".into(), format!("{} Hz", report.rate)],
        ],
        &report.measurement,
    )
}

fn measurement_rows(
    out: impl Write,
    header: impl IntoIterator<Item = [String; 2]>,
    measurement: &Measurement,
) -> Result<()> {
    if measurement.silent {
        return rows(out, std::iter::once(["silent".into(), String::new()]));
    }
    let level = |value: Option<f64>, precision: usize, unit: &str| {
        value.map_or_else(|| "n/a".into(), |v| format!("{v:.precision$}{unit}"))
    };
    let speaker = measurement.small_speaker;
    let speaker_bands = speaker.into_iter().flat_map(|speaker| {
        [
            ("speaker upper bass", speaker.upper_bass_db),
            ("speaker low-mid", speaker.low_mid_db),
            ("speaker mid", speaker.mid_db),
            ("speaker presence", speaker.presence_db),
        ]
        .map(|(label, value)| [label.into(), level(value, 1, " dB rel. speaker")])
    });
    let clipped = if measurement.clipped_samples == 0 {
        "no".into()
    } else {
        measurement.clipped_samples.to_string()
    };
    let reduction = measurement.limiter_reduction_db;
    let limiter = (reduction < -0.05).then(|| ["limiter".into(), format!("{reduction:.1} dB")]);
    rows(
        out,
        header
            .into_iter()
            .chain([
                [
                    "duration".into(),
                    format!("{:.2} s", measurement.duration_s),
                ],
                ["peak".into(), level(measurement.peak_dbfs, 1, " dBFS")],
                [
                    "true peak".into(),
                    level(measurement.true_peak_dbtp, 1, " dBTP"),
                ],
                ["rms".into(), level(measurement.rms_dbfs, 1, " dBFS")],
                ["loudness".into(), level(measurement.lufs, 1, " LUFS")],
                ["PLR".into(), level(measurement.plr_db, 1, " dB")],
                ["centroid".into(), level(measurement.centroid_hz, 0, " Hz")],
                ["low".into(), level(measurement.low_db, 1, " dB rel. RMS")],
                [
                    "low-mid".into(),
                    level(measurement.low_mid_db, 1, " dB rel. RMS"),
                ],
                ["mid".into(), level(measurement.mid_db, 1, " dB rel. RMS")],
                ["high".into(), level(measurement.high_db, 1, " dB rel. RMS")],
                [
                    "side/mid".into(),
                    level(measurement.side_to_mid_db, 1, " dB"),
                ],
                [
                    "phase correlation".into(),
                    level(measurement.phase_correlation, 2, ""),
                ],
                [
                    "low phase correlation".into(),
                    level(measurement.low_phase_correlation, 2, ""),
                ],
                [
                    "low mono loss".into(),
                    level(measurement.low_mono_loss_db, 1, " dB"),
                ],
                [
                    "small speaker".into(),
                    level(speaker.map(|meter| meter.survival_db), 1, " dB rel. RMS"),
                ],
                ["clipped".into(), clipped],
            ])
            .chain(limiter)
            .chain(speaker_bands),
    )
}

pub(crate) fn failure(error: &anyhow::Error, json: bool) -> ExitCode {
    let mut out = io::stderr().lock();
    if json {
        let data = if let Some(error) = error.downcast_ref::<RequestError>() {
            json!({"error":error})
        } else if let Some(error) = error.downcast_ref::<ff_core::CommandError>() {
            json!({"error":error})
        } else {
            json!({"error":{"code":"cli_error","message":format!("{error:#}"),"hint":"Use --help for command usage."}})
        };
        drop(write_json(out, &data));
    } else {
        drop(writeln!(out, "error: {error:#}"));
        let correction = error
            .downcast_ref::<RequestError>()
            .map(|error| (error.code.as_str(), error.hint.as_str()))
            .or_else(|| {
                error
                    .downcast_ref::<ff_core::CommandError>()
                    .map(|error| (error.code(), error.hint()))
            });
        if let Some((
            "library_exists" | "library_file_exists" | "library_export" | "pkexec_missing",
            hint,
        )) = correction
        {
            drop(writeln!(out, "Hint: {hint}"));
        }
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
