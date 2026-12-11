use std::path::Path;

use ff_core::{CommandError, Pitch, Project, pitch_name};
use ff_dsp::{Fundamental, estimate_fundamental};
use serde_json::{Value, json};

use crate::media::{self, probe::Target};

pub(super) fn file(file: &Path) -> Result<Value, CommandError> {
    let pcm = media::decode(file)?;
    let mut reply = reading(estimate_fundamental(&pcm.frames, pcm.rate));
    reply["file"] = json!(media::file_name(file));
    Ok(reply)
}

pub(super) fn detect(
    project: &Project,
    path: Option<&Path>,
    id: &str,
    pad: Option<Pitch>,
) -> Result<Value, CommandError> {
    let target = Target::resolve(project, id, pad)?;
    let mut reply = reading(target.measure(project, path.and_then(Path::parent))?);
    reply["target"] = json!(id);
    if let Target::Instrument { pad, pitch, .. } = target {
        reply["probe_note"] = json!(pitch_name(pitch.midi()));
        if let Some(pad) = pad {
            reply["pad"] = json!(pitch_name(pad.note.midi()));
        }
    }
    Ok(reply)
}

/// Formats a pitch reading or tune edit for the CLI and prompt overlay.
#[must_use]
pub fn pitch_summary(command: &str, reply: &Value) -> String {
    if command == "tune set" {
        tune_summary(reply)
    } else {
        fundamental_summary(reply)
    }
}

fn fundamental_summary(reply: &Value) -> String {
    let source = reply["target"]
        .as_str()
        .or_else(|| reply["file"].as_str())
        .unwrap_or("Audio");
    let source = match (reply["pad"].as_str(), reply["probe_note"].as_str()) {
        (Some(pad), Some(probe)) => format!("{source} (pad {pad}, probe {probe})"),
        (_, Some(probe)) => format!("{source} (probe {probe})"),
        _ => source.to_owned(),
    };
    let confidence = reply["confidence"].as_f64().unwrap_or_default();
    match (
        reply["hz"].as_f64(),
        reply["note"].as_str(),
        reply["cents"].as_f64(),
    ) {
        (Some(hz), Some(note), Some(cents)) => {
            format!("{source}: {hz:.2} Hz ({note}, {cents:+.1} cents), confidence {confidence:.2}")
        }
        _ => format!("{source}: no settled pitch, confidence {confidence:.2}"),
    }
}

fn tune_summary(reply: &Value) -> String {
    let target = reply["target"].as_str().unwrap_or("Sound");
    let source = if let Some(pad) = reply["pad"].as_str() {
        format!("{target} (pad {pad})")
    } else {
        target.to_owned()
    };
    let hz = reply["from_hz"].as_f64().unwrap_or_default();
    let note = reply["to_note"].as_str().unwrap_or("?");
    if reply["already_tuned"].as_bool() == Some(true) {
        return format!("{source}: {hz:.2} Hz (already tuned to {note})");
    }
    let delta = reply["delta_cents"].as_i64().unwrap_or_default();
    let setting = if let Some(cents) = reply["pitch_cents"].as_i64() {
        format!("clip pitch {cents:+} cents")
    } else if let Some(pitch) = reply["pad_pitch"]
        .as_u64()
        .and_then(|value| u8::try_from(value).ok())
    {
        format!("pad pitch {}", pitch_name(pitch))
    } else {
        format!("sampler key {}", reply["sampler_key"])
    };
    format!("{source}: {hz:.2} Hz → {note} ({delta:+} cents; {setting})")
}

fn reading(estimate: Option<Fundamental>) -> Value {
    let Some(Fundamental { hz, confidence }) = estimate else {
        return json!({"hz": null, "note": null, "cents": null, "confidence": 0.0});
    };
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = midi.round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the offline search is within MIDI range"
    )]
    let note = pitch_name(nearest as u8);
    json!({"hz": hz, "note": note, "cents": 100.0 * (midi - nearest), "confidence": confidence})
}
