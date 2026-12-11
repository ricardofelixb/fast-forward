use std::fmt::Write as _;

use ff_core::shift_label;
use serde_json::Value;

/// Formats a scale match without implying that transposition changed the source mode.
#[must_use]
pub fn scale_match_summary(reply: &Value) -> String {
    let clip = reply["clip"].as_str().unwrap_or("?");
    let root = reply["detected"]["root"].as_str().unwrap_or("?");
    let mode = reply["detected"]["mode"].as_str().unwrap_or("?");
    let target = reply["target_scale"].as_str().unwrap_or("?");
    let cents = reply["pitch_cents"]
        .as_i64()
        .and_then(|cents| i32::try_from(cents).ok());
    let shift = shift_label(cents.unwrap_or_default());
    let action = if reply["already_matched"].as_bool() == Some(true) {
        "already matched"
    } else {
        "matched tonic"
    };
    format!("{clip}: {action} ({root} {mode} → {target}); clip pitch {shift}.")
}

/// Formats the project key detector or report reply for CLI and window output.
#[must_use]
pub fn scale_summary(reply: &Value) -> String {
    let mut text = String::new();
    let song = reply["scale"].as_str();
    if let Some(rows) = reply["rows"].as_array() {
        for row in rows {
            write_row(&mut text, row, song);
        }
        if let Some(skipped) = reply["skipped"].as_array() {
            for row in skipped {
                write_target(&mut text, row);
                let reason = row["reason"].as_str().unwrap_or("unknown");
                let _ = writeln!(text, ": skipped ({reason})");
            }
        }
        let (name, confidence) = key_text(&reply["overall"]);
        let _ = writeln!(text, "Overall: {name} (confidence {confidence:.2})");
    } else {
        write_row(&mut text, reply, song);
    }
    text
}

fn key_text(row: &Value) -> (&str, f64) {
    (
        row["name"].as_str().unwrap_or("no key detected"),
        row["confidence"].as_f64().unwrap_or(0.0),
    )
}

fn write_target(text: &mut String, row: &Value) {
    let target = row["target"].as_str().unwrap_or("?");
    text.push_str(target);
    if let Some(track) = row["track"].as_str().filter(|&track| track != target) {
        let _ = write!(text, " ({track})");
    }
}

fn write_row(text: &mut String, row: &Value, song: Option<&str>) {
    write_target(text, row);
    let (name, confidence) = key_text(row);
    let _ = write!(text, ": {name}, confidence {confidence:.2}");
    if let Some(cents) = row["tuning_cents"].as_i64() {
        let _ = write!(text, ", tuning {cents} cents");
    }
    if let (Some(relation), Some(song)) = (row["match"].as_str(), song) {
        let _ = write!(text, ": {relation} with {song}");
    }
    if let Some(count) = row["off_scale"].as_u64() {
        let _ = write!(text, ", {count} off-scale");
    }
    text.push('\n');
}
