//! Section boundaries and levels from a single pass over each render.

use std::{ops::Range, path::Path, sync::Arc};

use anyhow::Result;
use ff_core::{AutomationScale, ControlOwner, Project, Ticks};
use ff_dsp::{BarLevels, Render, SAMPLE_RATE};
use serde::{Deserialize, Serialize};

/// Arrangement report over a beat range, with bars aligned to beat zero.
#[derive(Debug, Deserialize, Serialize)]
pub struct Overview {
    /// Requested start beat.
    pub from: f64,
    /// End beat before any tail.
    pub to: f64,
    /// Number of bars, counting partial bars at the ends.
    pub bars: usize,
    /// IDs of tracks excluded by mute or solo.
    pub muted: Vec<String>,
    /// Sections in song order.
    pub sections: Vec<Section>,
}

/// Bars grouped by changes in activity, mix RMS or low-end level.
#[derive(Debug, Deserialize, Serialize)]
pub struct Section {
    /// First beat covered by this section.
    pub start: f64,
    /// Beat immediately after this section.
    pub end: f64,
    /// Number of bars covered, counting partial bars.
    pub bars: usize,
    /// Rules that opened this section.
    pub reasons: Vec<String>,
    /// Tracks active in at least half the bars, loudest RMS first.
    pub tracks: Vec<SectionTrack>,
    /// Levels of the full mix.
    pub mix: SectionMix,
    /// Tracks that were not active in the previous section.
    pub entering: Vec<String>,
    /// Tracks that were active in the previous section but not here.
    pub leaving: Vec<String>,
    /// Automation on audible tracks, unmuted returns and the master in this section.
    pub automation: Vec<SectionLane>,
}

/// Levels of an isolated track over the whole section.
#[derive(Debug, Deserialize, Serialize)]
pub struct SectionTrack {
    /// Track ID.
    pub id: String,
    /// Track name.
    pub name: String,
    /// Mean RMS power in dBFS.
    pub rms_dbfs: f64,
    /// Peak in dBFS.
    pub peak_dbfs: f64,
}

/// Section levels at the master output.
#[derive(Debug, Deserialize, Serialize)]
pub struct SectionMix {
    /// Mean RMS power in dBFS, or none for silence.
    pub rms_dbfs: Option<f64>,
    /// Peak in dBFS, or none for silence.
    pub peak_dbfs: Option<f64>,
    /// 20–80 Hz band power relative to full-band mono power.
    pub low_db: Option<f64>,
}

/// A lane with a breakpoint or changing value in the section.
#[derive(Debug, Deserialize, Serialize)]
pub struct SectionLane {
    /// Mixer strip ID: `tN`, `rN` or `master`.
    pub track: String,
    /// Automated control.
    pub target: String,
    /// Number of points in the half-open section range.
    pub points: usize,
    /// Lane value at the section's start beat.
    pub from_value: f64,
    /// Lane value at the section's end beat.
    pub to_value: f64,
    /// Whether automation on the lane is enabled.
    pub enabled: bool,
}

const ACTIVE_DBFS: f64 = -50.0;
const CHANGE_FLOOR_DBFS: f64 = -120.0;

pub(super) fn read(
    project: &Project,
    path: Option<&Path>,
    from: Ticks,
    to: Option<Ticks>,
) -> Result<Overview> {
    let pool = super::render_pool(project, path, SAMPLE_RATE)?;
    let render =
        |track| Render::with_audio(project, &pool, track, from, to, Some(0.0), SAMPLE_RATE);
    let mix = render(None)?;
    let (from, end) = mix.beat_range();
    let span = Ticks::BAR.beats();
    let bar_end = (end / span).round() * span;
    // The default end goes through seconds and back; don't create a phantom bar.
    let to = if to.is_none() && (bar_end - end).abs() <= end * f64::EPSILON {
        bar_end
    } else {
        end
    };
    let (audible, muted): (Vec<_>, Vec<_>) = project
        .tracks()
        .iter()
        .map(Arc::as_ref)
        .partition(|track| project.audible(track));
    let muted = muted
        .into_iter()
        .map(|track| track.id().to_owned())
        .collect();
    if to <= from {
        return Ok(Overview {
            from,
            to,
            bars: 0,
            muted,
            sections: Vec::new(),
        });
    }
    let mix = mix.prepare_plugins()?.try_bar_levels(to, true)?;
    let track_levels = audible
        .iter()
        .map(|track| {
            render(Some(track.id()))?
                .prepare_plugins()?
                .try_bar_levels(to, false)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let origin = (from / span).floor() * span;
    let beat = |bar| origin + bar as f64 * span;
    let mut previous = vec![false; audible.len()];
    let sections = boundaries(&mix, &track_levels)
        .into_iter()
        .map(|(bars, reasons)| {
            let start = beat(bars.start).max(from);
            let end = beat(bars.end).min(to);
            let mut entering = Vec::new();
            let mut leaving = Vec::new();
            let mut tracks = Vec::new();
            for ((track, levels), was_active) in
                audible.iter().zip(&track_levels).zip(&mut previous)
            {
                let levels = &levels[bars.clone()];
                let playing =
                    levels.iter().filter(|&&bar| active(bar)).count() >= levels.len().div_ceil(2);
                if playing && !*was_active {
                    entering.push(track.id().to_owned());
                } else if !playing && *was_active {
                    leaving.push(track.id().to_owned());
                }
                *was_active = playing;
                if playing {
                    let levels = total(levels);
                    tracks.push(SectionTrack {
                        id: track.id().to_owned(),
                        name: track.name().to_owned(),
                        rms_dbfs: levels.rms_dbfs().expect("an active bar contains audio"),
                        peak_dbfs: levels.peak_dbfs().expect("an active bar contains audio"),
                    });
                }
            }
            tracks.sort_by(|a, b| b.rms_dbfs.total_cmp(&a.rms_dbfs));
            let levels = total(&mix[bars.clone()]);
            Section {
                start,
                end,
                bars: bars.len(),
                reasons,
                tracks,
                mix: SectionMix {
                    rms_dbfs: levels.rms_dbfs(),
                    peak_dbfs: levels.peak_dbfs(),
                    low_db: levels.low_db(),
                },
                entering,
                leaving,
                automation: automation(project, start, end),
            }
        })
        .collect();
    Ok(Overview {
        from,
        to,
        bars: mix.len(),
        muted,
        sections,
    })
}

fn total(bars: &[BarLevels]) -> BarLevels {
    bars.iter().fold(BarLevels::default(), |mut sum, &bar| {
        sum.include(bar);
        sum
    })
}

fn active(bar: BarLevels) -> bool {
    bar.rms_dbfs().is_some_and(|db| db > ACTIVE_DBFS)
}

fn boundaries(mix: &[BarLevels], tracks: &[Vec<BarLevels>]) -> Vec<(Range<usize>, Vec<String>)> {
    let changed = |a: Option<f64>, b: Option<f64>, threshold| {
        let floor = |db: Option<f64>| db.unwrap_or(CHANGE_FLOOR_DBFS).max(CHANGE_FLOOR_DBFS);
        (floor(a) - floor(b)).abs() >= threshold
    };
    let mut starts = vec![(0, vec!["start".to_owned()])];
    for bar in 1..mix.len() {
        let (a, b) = (mix[bar - 1], mix[bar]);
        let reasons = [
            (
                "tracks",
                tracks
                    .iter()
                    .any(|track| active(track[bar - 1]) != active(track[bar])),
            ),
            ("level", changed(a.rms_dbfs(), b.rms_dbfs(), 4.0)),
            ("low_end", changed(a.low_dbfs(), b.low_dbfs(), 8.0)),
        ]
        .into_iter()
        .filter(|&(_, applies)| applies)
        .map(|(name, _)| name.to_owned())
        .collect::<Vec<_>>();
        if !reasons.is_empty() {
            starts.push((bar, reasons));
        }
    }
    starts.push((mix.len(), Vec::new()));
    let mut sections: Vec<(Range<usize>, Vec<String>)> = Vec::new();
    for pair in starts.windows(2) {
        let (start, reasons) = &pair[0];
        let end = pair[1].0;
        if let Some((previous, _)) = sections.last_mut()
            && (end - start < 2 || *start == 1)
        {
            // A short opening merges forward, but keeps the start reason.
            previous.end = end;
        } else {
            sections.push((*start..end, reasons.clone()));
        }
    }
    sections
}

fn automation(project: &Project, start: f64, end: f64) -> Vec<SectionLane> {
    project
        .control_owners()
        .filter(|owner| match owner {
            ControlOwner::Track(track) => project.audible(track),
            ControlOwner::Return(ret) => !ret.muted(),
            ControlOwner::Master(_) => true,
        })
        .flat_map(|owner| {
            owner.lanes().iter().filter_map(move |lane| {
                let scale = project
                    .resolve_control(owner, lane.target())
                    .map_or(AutomationScale::Linear, |control| control.scale);
                let points = lane.points();
                let first = points.partition_point(|point| point.beat().beats() < start);
                let last = points.partition_point(|point| point.beat().beats() < end);
                let (from_value, to_value) =
                    (lane.value_at(start, scale), lane.value_at(end, scale));
                (first < last
                    || (from_value - to_value).abs()
                        > f64::EPSILON * from_value.abs().max(to_value.abs()))
                .then(|| SectionLane {
                    track: owner.id().to_owned(),
                    target: lane.target().to_owned(),
                    points: last - first,
                    from_value,
                    to_value,
                    enabled: lane.enabled(),
                })
            })
        })
        .collect()
}
