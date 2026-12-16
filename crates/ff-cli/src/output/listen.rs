use std::io::{self, Write};

use anyhow::Result;
use ff_engine::query::ordered_listen;
use serde_json::Value;

use super::{bar_range, write_json};

pub(super) fn report(data: Value, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        return write_json(out, &ordered_listen(data)?);
    }
    if data["source"] == "history" {
        history(&mut out, &data)?;
    } else {
        render(&mut out, &data)?;
    }
    let audio = &data["audio"];
    let path = audio["file"]
        .as_str()
        .expect("listen report has a WAV path");
    writeln!(
        out,
        "WAV {}, {:.3} s, {} Hz, {}-bit stereo.",
        path.escape_debug(),
        number(&audio["duration_s"]),
        audio["rate"],
        audio["bits"]
    )?;
    measurement(out, &data["measured"])
}

fn number(value: &Value) -> f64 {
    value.as_f64().expect("listen report contains this number")
}

fn bars(range: &Value) -> String {
    let first = &range["from"];
    let last = &range["to"];
    let first_bar = number(&first["bar"]);
    let end_bar = number(&last["bar"]) - f64::from(last["beat_in_bar"] == 1.0);
    bar_range(
        first_bar,
        end_bar.max(first_bar),
        number(&first["beat"]),
        number(&last["beat"]),
    )
}

fn render(mut out: impl Write, data: &Value) -> Result<()> {
    let bars = bars(&data["range"]);
    let scope = data["scope"].as_str().expect("listen report has a scope");
    let label = if scope == "mix" { "the mix" } else { scope };
    let tempo = number(&data["tempo_bpm"]);
    let tail = number(&data["tail_s"]);
    write!(
        out,
        "Fresh render of {label}, {bars}, {tempo} BPM, 4/4, tail {tail} s"
    )?;
    if let Some(default) = data["range"]["default"].as_str() {
        write!(out, ", {default} range")?;
    }
    if data["range"]["truncated"] == true {
        write!(out, ", truncated")?;
    }
    writeln!(out, ".")?;
    project_line(&mut out, &data["project"])?;
    let tracks = data["tracks"].as_array().expect("listen report has tracks");
    write!(out, "Tracks:")?;
    if tracks.is_empty() {
        write!(out, " none")?;
    }
    for (index, row) in tracks.iter().enumerate() {
        let id = row["id"].as_str().expect("listen track has an ID");
        let name = row["name"].as_str().expect("listen track has a name");
        let sound = row["sound"]
            .as_str()
            .or_else(|| row["kind"].as_str())
            .expect("listen track has a kind");
        let muted = if row["muted"] == true { ", muted" } else { "" };
        let soloed = if row["soloed"] == true {
            ", soloed"
        } else {
            ""
        };
        if index != 0 {
            write!(out, ",")?;
        }
        write!(
            out,
            " {id} {} ({}{muted}{soloed})",
            name.escape_debug(),
            sound.escape_debug()
        )?;
    }
    writeln!(out, ".")?;
    if scope != "mix" && tracks.first().is_some_and(|track| track["muted"] == true) {
        writeln!(out, "{scope} is muted in the mix; this plays it alone.")?;
    }
    Ok(())
}

pub(super) fn cues(mut out: impl Write, data: &Value) -> Result<()> {
    if data["enabled"] != true {
        writeln!(out, "Speech cues are off.")?;
        return Ok(());
    }
    let input = &data["input"];
    let device = input["device"].as_str().unwrap_or("unknown");
    write!(
        out,
        "Cues on input {} channel {}",
        device.escape_debug(),
        input["channel"]
    )?;
    if input["state"] != "active" {
        write!(out, " ({})", input["state"].as_str().unwrap_or("off"))?;
    }
    let gain = data["detector"]["gain_db"].as_f64().unwrap_or_default();
    if gain > 0.0 {
        write!(out, ", detector gain +{gain} dB")?;
    }
    let cues = data["cues"].as_array().expect("cue status contains a list");
    if cues.is_empty() {
        writeln!(out, ": no cues.")?;
    } else {
        for (index, cue) in cues.iter().enumerate() {
            let separator = if index == 0 { ": " } else { "  " };
            writeln!(
                out,
                "{separator}{}, {:.1} s ago, ±{} ms.",
                cue_position(cue),
                number(&cue["ago_s"]),
                cue["uncertainty_ms"]
            )?;
        }
    }
    let rejected = &data["rejected"];
    writeln!(
        out,
        "Rejected: {} short, {} quiet, {} bleed, {} refractory.",
        rejected["short"], rejected["quiet"], rejected["bleed"], rejected["refractory"]
    )?;
    Ok(())
}

fn cue_position(cue: &Value) -> String {
    let at = &cue["onset"];
    let id = cue["id"].as_str().expect("cue has an ID");
    format!(
        "{id} at bar {} beat {:.3} (beat {:.3})",
        at["bar"],
        number(&at["beat_in_bar"]),
        number(&at["beat"])
    )
}

fn history(mut out: impl Write, data: &Value) -> Result<()> {
    writeln!(
        out,
        "Captured master output (actual playback, after A/B trim, before click and count-in): last {:.1} s of {} s requested, ended {:.1} s ago.",
        number(&data["captured_s"]),
        number(&data["requested_s"]),
        number(&data["ended_ago_s"])
    )?;
    if let Some(cue) = data.get("cue") {
        let offset = number(&cue["onset_in_wav_s"]);
        let uncertainty = &cue["uncertainty_ms"];
        let after = (number(&data["captured_s"]) - offset).max(0.0);
        let position = cue_position(cue);
        if offset < 0.0 {
            writeln!(
                out,
                "Cue {position}, {:.3} s before this WAV, ±{uncertainty} ms; window ends {after:.1} s after it.",
                -offset
            )?;
        } else {
            writeln!(
                out,
                "Cue {position}, {offset:.3} s into this WAV, ±{uncertainty} ms; window ends {after:.1} s after it."
            )?;
        }
    }
    project_line(&mut out, &data["project"])?;
    let segments = data["segments"]
        .as_array()
        .expect("history report has segments");
    for segment in segments.iter().take(8) {
        let start = number(&segment["start_s"]);
        let end = start + number(&segment["duration_s"]);
        let cause = segment["cause"].as_str().expect("segment has a cause");
        writeln!(
            out,
            "{start:.3}–{end:.3} s, {}, {} BPM, revision {}, {cause}",
            bars(segment),
            number(&segment["tempo_bpm"]),
            segment["revision"]
        )?;
    }
    if segments.len() > 8 {
        writeln!(out, "+{} more segments; use --json.", segments.len() - 8)?;
    }
    Ok(())
}

fn project_line(mut out: impl Write, project: &Value) -> Result<()> {
    let file = project["file"].as_str().unwrap_or("(no file)");
    write!(out, "Project {}", file.escape_debug())?;
    if let Some(revision) = project["revision"].as_u64() {
        write!(out, ", revision {revision}")?;
        if project["dirty"] == true {
            write!(out, " (unsaved)")?;
        }
    }
    if let Some(side) = project["ab"]["side"].as_str() {
        let title = project["ab"]["title"].as_str().expect("A/B has a title");
        write!(out, ", A/B side {side} \"{}\"", title.escape_debug())?;
    }
    writeln!(out, ".")?;
    Ok(())
}

fn measurement(mut out: impl Write, measured: &Value) -> Result<()> {
    if measured["silent"] == true {
        writeln!(out, "Silent: peak below -90 dBFS.")?;
    } else {
        let level = |key, unit| {
            measured
                .get(key)
                .and_then(Value::as_f64)
                .map_or_else(|| "n/a".into(), |value| format!("{value:.1} {unit}"))
        };
        let centroid = measured["centroid_hz"]
            .as_f64()
            .map_or_else(|| "n/a".into(), |hz| format!("{hz} Hz"));
        write!(
            out,
            "Measured from this WAV: peak {}, true peak {}, RMS {}, {}, centroid {centroid}",
            level("peak_dbfs", "dBFS"),
            level("true_peak_dbtp", "dBTP"),
            level("rms_dbfs", "dBFS"),
            level("lufs", "LUFS")
        )?;
        if measured["limiter_reduction_db"].is_number() {
            write!(out, ", limiter {}", level("limiter_reduction_db", "dB"))?;
        }
        writeln!(out, ", {} clipped samples.", measured["clipped_samples"])?;
    }
    Ok(())
}
