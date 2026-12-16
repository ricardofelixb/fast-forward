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
    let first = &data["range"]["from"];
    let last = &data["range"]["to"];
    let number = |v: &Value| v.as_f64().expect("listen report contains this number");
    let bars = bar_range(
        number(&first["bar"]),
        number(&last["bar"]) - f64::from(last["beat_in_bar"] == 1.0),
        number(&first["beat"]),
        number(&last["beat"]),
    );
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
    let project = &data["project"];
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
        if measured.get("limiter_reduction_db").is_some() {
            write!(out, ", limiter {}", level("limiter_reduction_db", "dB"))?;
        }
        writeln!(out, ", {} clipped samples.", measured["clipped_samples"])?;
    }
    Ok(())
}
