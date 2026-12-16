use std::path::Path;

use anyhow::{Context, Result};
use ff_core::{AbSide, Command, CommandError, Project, Ticks, TrackKind};
use ff_dsp::{AudioPool, Render, SAMPLE_RATE, frames};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{render_pool, render_target, scoped_render_in};
use crate::{Status, media, query_wav::encode_and_measure};

#[derive(Deserialize, Serialize)]
struct Report {
    source: String,
    scope: String,
    project: Identity,
    range: Range,
    tempo_bpm: f64,
    beats_per_bar: u32,
    tail_s: f64,
    tracks: Vec<Track>,
    audio: Audio,
    measured: Measured,
}

#[derive(Deserialize, Serialize)]
struct Identity {
    file: Option<String>,
    live: bool,
    revision: Option<u64>,
    dirty: Option<bool>,
    ab: Option<Audition>,
}

#[derive(Deserialize, Serialize)]
struct Audition {
    side: AbSide,
    title: String,
}

#[derive(Deserialize, Serialize)]
struct Range {
    from: Position,
    to: Position,
    default: Option<DefaultRange>,
    truncated: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DefaultRange {
    Loop,
    Start,
    Partial,
}

#[derive(Deserialize, Serialize)]
struct Position {
    beat: f64,
    bar: u64,
    beat_in_bar: f64,
}

#[derive(Deserialize, Serialize)]
struct Track {
    id: String,
    name: String,
    kind: String,
    sound: Option<String>,
    muted: bool,
    soloed: bool,
}

#[derive(Deserialize, Serialize)]
struct Audio {
    file: String,
    mime_type: String,
    rate: u32,
    channels: u16,
    bits: u16,
    duration_s: f64,
}

#[derive(Deserialize, Serialize)]
struct Measured {
    peak_dbfs: Option<f64>,
    true_peak_dbtp: Option<f64>,
    rms_dbfs: Option<f64>,
    lufs: Option<f64>,
    centroid_hz: Option<f64>,
    clipped_samples: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    limiter_reduction_db: Option<f64>,
    silent: bool,
}

/// Restores the fixed field order of a listen reply after transport through JSON values.
///
/// # Errors
/// Returns an error if the value is not a listen reply.
pub fn ordered_listen(reply: Value) -> Result<impl Serialize> {
    Ok(serde_json::from_value::<Report>(reply)?)
}

pub(crate) fn read(
    project: &Project,
    path: Option<&Path>,
    command: &Command,
    live: Option<&Status>,
) -> Result<Value> {
    let Command::Listen {
        track,
        from,
        to,
        tail,
        out,
    } = command
    else {
        unreachable!("listen query is dispatched only for Listen");
    };
    command.validate()?;
    if let Some(track) = track {
        project.track(track)?;
    }
    let file = std::path::absolute(
        out.as_deref()
            .context("listen requires a WAV destination")?,
    )?;
    render_target(path, &file)?;
    let pool = render_pool(project, path, SAMPLE_RATE)?;
    let (from, to, default, truncated) = bounds(project, &pool, track.as_deref(), *from, *to)?;
    let (render, scope) = scoped_render_in(
        project,
        &pool,
        (track.as_deref(), None, None),
        from,
        Some(to),
        *tail,
    )?;
    let mut render = render.cap_tail(2.0);
    let max_frames = render.max_frames();
    let measured = encode_and_measure(
        |buffer| render.try_read(buffer),
        &file,
        SAMPLE_RATE,
        max_frames,
    )
    .with_context(|| format!("could not render {}", file.display()))?;
    let at = |beat: Ticks| frames(beat.beats() * (60.0 / project.tempo()), SAMPLE_RATE);
    let body = at(to).saturating_sub(at(from)) as f64 / f64::from(SAMPLE_RATE);
    let db = |value: f64| round(value, 10.0);
    Ok(serde_json::to_value(Report {
        source: "render".into(),
        scope,
        project: Identity {
            file: path.map(|path| {
                if live.is_some() || path.is_absolute() {
                    media::file_name(path).into_owned()
                } else {
                    path.to_string_lossy().into_owned()
                }
            }),
            live: live.is_some(),
            revision: live.map(|status| status.revision),
            dirty: live.map(|status| status.dirty),
            ab: live
                .and_then(|status| status.ab.as_ref())
                .map(|ab| Audition {
                    side: ab.side,
                    title: ab.title.clone(),
                }),
        },
        range: Range {
            from: position(from),
            to: position(to),
            default,
            truncated,
        },
        tempo_bpm: project.tempo(),
        beats_per_bar: 4,
        tail_s: round((measured.duration_s - body).max(0.0), 1000.0),
        tracks: tracks(project, track.as_deref(), from, to),
        audio: Audio {
            file: file.display().to_string(),
            mime_type: "audio/wav".into(),
            rate: SAMPLE_RATE,
            channels: 2,
            bits: 16,
            duration_s: round(measured.duration_s, 1000.0),
        },
        measured: Measured {
            peak_dbfs: measured.peak_dbfs.map(db),
            true_peak_dbtp: measured.true_peak_dbtp.map(db),
            rms_dbfs: measured.rms_dbfs.map(db),
            lufs: measured.lufs.map(db),
            centroid_hz: measured.centroid_hz.map(|hz| round(hz, 10.0)),
            clipped_samples: measured.clipped_samples,
            limiter_reduction_db: track.is_none().then(|| db(-render.limiter_reduction_db())),
            silent: measured.silent,
        },
    })?)
}

fn bounds(
    project: &Project,
    pool: &AudioPool,
    track: Option<&str>,
    from: Option<Ticks>,
    to: Option<Ticks>,
) -> Result<(Ticks, Ticks, Option<DefaultRange>, bool)> {
    let song_end = || -> Result<f64> {
        // Inspect the same schedule as measure without opening plugins or reading a sample.
        Ok(Render::with_audio(
            project,
            pool,
            track,
            Ticks::ZERO,
            None,
            Some(0.0),
            SAMPLE_RATE,
        )?
        .beat_range()
        .1)
    };
    let region = project.loop_region();
    let (start, end, default) = match (from, to) {
        (Some(a), Some(b)) => (a, b, None),
        (Some(a), None) => (
            a,
            Ticks::try_from((a.beats() + 16.0).min(song_end()?).max(a.beats()))?,
            Some(DefaultRange::Partial),
        ),
        (None, Some(b)) => (
            Ticks::try_from((b.beats() - 16.0).max(0.0))?,
            b,
            Some(DefaultRange::Partial),
        ),
        (None, None) if region.enabled() => {
            (region.start(), region.end(), Some(DefaultRange::Loop))
        }
        (None, None) => (
            Ticks::ZERO,
            Ticks::try_from(song_end()?.min(32.0))?,
            Some(DefaultRange::Start),
        ),
    };
    let span = end.beats() - start.beats();
    let max_beats = project.tempo() / 2.0;
    if span <= 0.0 {
        return Err(CommandError::new(
            "listen_empty_range",
            format!(
                "Nothing to hear between beats {} and {}.",
                start.beats(),
                end.beats()
            ),
            "Add notes or clips, or pass --to.",
        )
        .into());
    }
    if span <= max_beats {
        return Ok((start, end, default, false));
    }
    if default.is_none() {
        let seconds = 60.0 * span / project.tempo();
        return Err(CommandError::new(
            "listen_too_long",
            format!(
                "beats {}–{} last {seconds:.1} s at {} BPM; listen allows 30 s.",
                start.beats(),
                end.beats(),
                project.tempo()
            ),
            "Pass a shorter --from/--to range.",
        )
        .into());
    }
    let bars = Ticks::BAR.beats();
    let length = Ticks::try_from((max_beats / bars).floor() * bars)?;
    let (start, end) = if to.is_some() {
        (end.checked_sub(length)?, end)
    } else {
        (start, start.checked_add(length)?)
    };
    Ok((start, end, default, true))
}

fn tracks(project: &Project, track: Option<&str>, from: Ticks, to: Ticks) -> Vec<Track> {
    project
        .tracks()
        .iter()
        .filter_map(|row| {
            let clip = row
                .clips()
                .iter()
                .find(|clip| clip.start() < to && from < clip.end());
            if !track.map_or_else(|| clip.is_some(), |id| row.id() == id) {
                return None;
            }
            let (kind, sound) = match row.kind() {
                TrackKind::Notes => (
                    "note",
                    row.patch().or_else(|| row.clap_id()).map(str::to_owned),
                ),
                TrackKind::Audio => (
                    "audio",
                    clip.and_then(|clip| clip.audio())
                        .map(|audio| media::file_name(Path::new(audio.file())).into_owned()),
                ),
            };
            Some(Track {
                id: row.id().into(),
                name: row.name().into(),
                kind: kind.into(),
                sound,
                muted: row.muted(),
                soloed: row.soloed(),
            })
        })
        .collect()
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale + 0.0
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "validated song beats give a nonnegative bar index that fits u64"
)]
fn position(tick: Ticks) -> Position {
    let bar = Ticks::BAR.beats();
    let beat = tick.beats();
    Position {
        beat: round(beat, 1000.0),
        bar: (beat / bar).floor() as u64 + 1,
        beat_in_bar: round(beat % bar + 1.0, 1000.0),
    }
}
