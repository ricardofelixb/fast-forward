mod summary;

use std::path::Path;

pub use summary::{scale_match_summary, scale_summary};

use anyhow::Result;
use ff_core::{Clip, CommandError, Note, Project, Round, Scale, Track, TrackKind, pitch_name};
use ff_dsp::{AudioPool, Chroma, KeyEstimate, SAMPLE_RATE, chroma, estimate_key};
use serde_json::{Value, json};

use super::render_pool;
use crate::media::analysis::{
    audio_frames, audio_key, confident_scale, estimated_scale, note_bins, tuning_cents,
};

pub(super) fn check(project: &Project, track: Option<&str>) -> Result<Value, CommandError> {
    let scale = project.require_scale()?;
    let mut checked = Vec::new();
    let mut skipped = Vec::new();
    if let Some(id) = track {
        checked.push(check_track(project.pitched_track(id)?, scale));
    } else {
        for track in project
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Notes)
        {
            if project.is_kit_track(track) {
                skipped.push(json!({"track": track.id(), "reason": "kit"}));
            } else {
                checked.push(check_track(track, scale));
            }
        }
    }
    Ok(json!({
        "scale": {"root": scale.root, "mode": scale.mode, "name": scale.to_string()},
        "tracks": checked, "skipped": skipped,
    }))
}

fn check_track(track: &Track, scale: Scale) -> Value {
    let off_scale: Vec<_> = track
        .clips()
        .iter()
        .flat_map(|clip| {
            off_scale_notes(clip, scale).map(move |note| {
                let pitch = note.pitch().midi();
                json!({
                    "note": note.id(), "clip": clip.id(), "pitch": pitch_name(pitch),
                    "start": note.start().beats(), "length": note.length().beats(),
                    "down": pitch_name(scale.snap(pitch, Round::Down)),
                    "up": pitch_name(scale.snap(pitch, Round::Up)),
                })
            })
        })
        .collect();
    json!({"track": track.id(), "notes": track.note_count(), "off_scale": off_scale})
}

fn off_scale_notes(clip: &Clip, scale: Scale) -> impl Iterator<Item = &Note> {
    clip.notes()
        .iter()
        .filter(move |note| !scale.contains(note.pitch().midi()))
}

pub(super) fn detect(project: &Project, path: Option<&Path>, target: &str) -> Result<Value> {
    let (track, clips) = if target.starts_with('c') {
        let (track, clip) = project.clip(target)?;
        (track, vec![clip])
    } else {
        let track = project.track(target)?;
        (
            track,
            track.clips().iter().filter(|clip| !clip.muted()).collect(),
        )
    };
    let mut row = if track.kind() == TrackKind::Notes {
        project.pitched_track(track.id())?;
        note_row(project, track, target, &note_bins(clips.iter().copied()))
    } else {
        let required = target.starts_with('c').then(|| clips[0].audio()).flatten();
        let pool = crate::media::render_pool(
            project,
            path.and_then(Path::parent),
            SAMPLE_RATE,
            required.map(ff_core::AudioClip::file),
        )?;
        audio_row(&pool, project, track, target, &clips)
    };
    if let Some(scale) = project.scale() {
        row["scale"] = json!(scale.to_string());
    }
    Ok(row)
}

pub(super) fn report(project: &Project, path: Option<&Path>) -> Result<Value> {
    let pool = if project.tracks().iter().any(|track| {
        track.kind() == TrackKind::Audio && track.clips().iter().any(|clip| !clip.muted())
    }) {
        render_pool(project, path, SAMPLE_RATE)?
    } else {
        AudioPool::default()
    };
    let mut overall = [0.0; 12];
    let mut rows = Vec::new();
    let mut skipped = Vec::new();
    for track in project.tracks() {
        let clips = track.clips();
        if project.is_kit_track(track) {
            skipped.extend(
                std::iter::once(track.id())
                    .chain(clips.iter().map(|clip| clip.id()))
                    .map(|target| json!({"target": target, "track": track.id(), "reason": "kit"})),
            );
            continue;
        }
        let clips: Vec<_> = clips
            .iter()
            .filter(|clip| {
                if clip.muted() {
                    skipped
                        .push(json!({"target": clip.id(), "track": track.id(), "reason": "muted"}));
                }
                !clip.muted()
            })
            .collect();
        if track.kind() == TrackKind::Notes {
            let bins = note_bins(clips.iter().copied());
            add_weighted(&mut overall, &bins, 60.0 / project.tempo());
            rows.push(report_note(project, track, track.id(), &clips, &bins));
            rows.extend(clips.iter().map(|&clip| {
                report_note(
                    project,
                    track,
                    clip.id(),
                    &[clip],
                    &note_bins(std::iter::once(clip)),
                )
            }));
        } else {
            let clip_rows: Vec<_> = clips
                .iter()
                .map(|clip| {
                    let (reading, pass_seconds) = audio_clip(&pool, project, clip);
                    if let Some(chroma) = &reading {
                        let last = clip.last_pass_length().beats() * (60.0 / project.tempo());
                        let played_seconds = pass_seconds
                            .mul_add(f64::from(clip.loops() - 1), last.min(pass_seconds));
                        add_weighted(&mut overall, &chroma.bins, played_seconds);
                    }
                    audio_clip_row(project, track, clip.id(), reading.as_ref())
                })
                .collect();
            let summary = if let [row] = clip_rows.as_slice() {
                let mut row = row.clone();
                row["target"] = json!(track.id());
                row
            } else {
                audio_row(&pool, project, track, track.id(), &clips)
            };
            rows.push(summary);
            rows.extend(clip_rows);
        }
    }
    let mut reply = json!({"rows": rows, "skipped": skipped, "overall": key_fields(estimate_key(&overall).as_ref())});
    if let Some(scale) = project.scale() {
        reply["scale"] = json!(scale.to_string());
    }
    Ok(reply)
}

fn add_weighted(total: &mut [f64; 12], bins: &[f64; 12], seconds: f64) {
    for (sum, bin) in total.iter_mut().zip(bins) {
        *sum += bin * seconds;
    }
}

fn audio_clip(pool: &AudioPool, project: &Project, clip: &Clip) -> (Option<Chroma>, f64) {
    let pass = audio_frames(pool, project, clip);
    let seconds = pass.len() as f64 / f64::from(SAMPLE_RATE);
    (chroma(pass, SAMPLE_RATE), seconds)
}

fn report_note(
    project: &Project,
    track: &Track,
    target: &str,
    clips: &[&Clip],
    bins: &[f64; 12],
) -> Value {
    let mut row = note_row(project, track, target, bins);
    if let Some(&scale) = project.scale() {
        row["off_scale"] = json!(
            clips
                .iter()
                .flat_map(|clip| off_scale_notes(clip, scale))
                .count()
        );
    }
    row
}

fn note_row(project: &Project, track: &Track, target: &str, bins: &[f64; 12]) -> Value {
    key_row(project, track, target, estimate_key(bins).as_ref())
}

fn audio_row(
    pool: &AudioPool,
    project: &Project,
    track: &Track,
    target: &str,
    clips: &[&Clip],
) -> Value {
    if let [clip] = clips {
        let (reading, _) = audio_clip(pool, project, clip);
        return audio_clip_row(project, track, target, reading.as_ref());
    }
    let reading = audio_key(pool, project, clips);
    let mut row = key_row(project, track, target, reading.as_ref().map(|(key, _)| key));
    row["tuning_cents"] = json!(reading.as_ref().map(|(_, chroma)| tuning_cents(chroma)));
    row
}

fn audio_clip_row(
    project: &Project,
    track: &Track,
    target: &str,
    reading: Option<&Chroma>,
) -> Value {
    let estimate = reading.and_then(|chroma| estimate_key(&chroma.bins));
    let mut row = key_row(project, track, target, estimate.as_ref());
    row["tuning_cents"] = json!(reading.map(tuning_cents));
    row
}

fn key_row(
    project: &Project,
    track: &Track,
    target: &str,
    estimate: Option<&KeyEstimate>,
) -> Value {
    let mut row = key_fields(estimate);
    row["target"] = json!(target);
    row["track"] = json!(track.id());
    row["kind"] = json!(track.kind());
    if let Some(song) = project.scale() {
        row["match"] = confident_scale(estimate)
            .map_or_else(|| json!("unknown"), |key| json!(song.relation(&key)));
    }
    row
}

pub(super) fn key_fields(estimate: Option<&KeyEstimate>) -> Value {
    let key = confident_scale(estimate);
    let alternatives: Vec<_> = estimate.into_iter().flat_map(|key| &key.alternatives)
        .map(|&(root, minor, score)| json!({"name": estimated_scale(root, minor).to_string(), "score": score}))
        .collect();
    json!({
        "root": key.map(|key| key.root), "mode": key.map(|key| key.mode),
        "name": key.map(|key| key.to_string()),
        "confidence": estimate.map_or(0.0, |key| key.confidence), "alternatives": alternatives,
    })
}
