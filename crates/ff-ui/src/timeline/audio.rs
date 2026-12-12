//! Audio clip edits and the cached waveform shared by the timeline and sidebar.

use std::sync::Arc;

use egui::{Color32, Painter, Rect};
use ff_core::{AudioClip, CLIP_GAIN, Clip, Command, FadeCurve, Ticks, ValueError};
use ff_engine::{Request, SessionHandle, Status, media::Peaks};

use super::{
    ClipAnchor,
    input::{AfterCommand, TimelineAction},
    view::FadeSide,
};
use crate::keys::TimelineShortcut as Shortcut;

const SOURCE_ROUNDOFF_SECONDS: f64 = 1e-9;

pub(crate) const fn curve_name(curve: FadeCurve) -> &'static str {
    match curve {
        FadeCurve::Linear => "linear",
        FadeCurve::EqualPower => "equal_power",
        FadeCurve::Exponential => "exponential",
    }
}

pub(super) fn edit_prompt(clip: &Clip, shortcut: Shortcut) -> Option<TimelineAction> {
    let audio = clip.audio()?;
    let (command, value) = match shortcut {
        Shortcut::AudioGain => ("audio gain", audio.gain_db().to_string()),
        Shortcut::AudioFade => (
            "audio fade",
            format!(
                "--in {} --out {} --curve {}",
                audio.fade_in(),
                audio.fade_out(),
                curve_name(audio.curve())
            ),
        ),
        Shortcut::AudioCrossfade => ("audio crossfade", audio.crossfade().to_string()),
        _ => return None,
    };
    Some(TimelineAction::Prompt(
        format!("{command} {}", clip.id()),
        Some(value),
    ))
}

impl FadeSide {
    fn lengths(self, audio: &AudioClip) -> (f64, f64) {
        match self {
            Self::In => (audio.fade_in(), audio.fade_out()),
            Self::Out => (audio.fade_out(), audio.fade_in()),
        }
    }

    pub(super) fn drag(self, clip: &Clip, delta: f64, step: f64) -> Option<FadeEdit> {
        let (current, other) = self.lengths(clip.audio()?);
        let limit = clip.length().beats() - if clip.loops() == 1 { other } else { 0.0 };
        let delta = if self == Self::In { delta } else { -delta };
        let beats = if delta.abs() < f64::EPSILON {
            current
        } else {
            (((current + delta) / step).round() * step).clamp(0.0, limit.max(0.0))
        };
        Some(FadeEdit { side: self, beats })
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FadeEdit {
    pub(super) side: FadeSide,
    beats: f64,
}

impl FadeEdit {
    pub(super) fn lengths(self, audio: &AudioClip) -> [f64; 2] {
        match self.side {
            FadeSide::In => [self.beats, audio.fade_out()],
            FadeSide::Out => [audio.fade_in(), self.beats],
        }
    }

    pub(super) fn command(self, clip: &Clip) -> Option<Command> {
        let (current, _) = self.side.lengths(clip.audio()?);
        ((self.beats - current).abs() > f64::EPSILON).then(|| Command::AudioFade {
            clip: clip.id().to_owned(),
            fade_in: (self.side == FadeSide::In).then_some(self.beats),
            fade_out: (self.side == FadeSide::Out).then_some(self.beats),
            curve: None,
        })
    }
}

pub(crate) fn step_gain(clip: &Clip, step: i8) -> Option<Command> {
    let current = clip.audio()?.gain_db();
    let db = (current + f64::from(step)).clamp(*CLIP_GAIN.start(), *CLIP_GAIN.end());
    ((current - db).abs() >= f64::EPSILON).then(|| Command::AudioGain {
        clip: clip.id().to_owned(),
        db,
    })
}

pub(crate) fn step_offset(clip: &Clip, delta: f64) -> Option<Command> {
    let audio = clip.audio()?;
    let seconds = (audio.offset() + delta).max(0.0);
    // A forward step can land just below the file end due to floating-point residue.
    let margin = if delta > 0.0 {
        SOURCE_ROUNDOFF_SECONDS
    } else {
        0.0
    };
    (audio.seconds() - seconds > margin && (seconds - audio.offset()).abs() > 0.0)
        .then(|| offset(clip, seconds))
}

fn offset(clip: &Clip, seconds: f64) -> Command {
    Command::AudioOffset {
        clip: clip.id().to_owned(),
        seconds,
    }
}

pub(crate) enum Waveform {
    Missing,
    Unavailable,
    Cached(Arc<Peaks>),
}

impl Waveform {
    pub(crate) fn load(audio: &AudioClip, status: &Status, handle: &SessionHandle) -> Self {
        if status
            .missing_audio
            .binary_search_by(|path| path.as_str().cmp(audio.file()))
            .is_ok()
        {
            Self::Missing
        } else {
            handle
                .peaks(audio.file())
                .map_or(Self::Unavailable, Self::Cached)
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "display scale fits f32 and bucket indices are clamped to the waveform"
    )]
    pub(crate) fn draw(
        &self,
        audio: &AudioClip,
        painter: &Painter,
        rect: Rect,
        color: Color32,
        source_elapsed_at: impl Fn(f32) -> f64,
        gain_at: impl Fn(f32) -> f32,
    ) {
        let Self::Cached(peaks) = self else { return };
        let buckets_per_second = f64::from(peaks.rate) / peaks.per as f64;
        let bucket = |x| (source_elapsed_at(x) + audio.offset()) * buckets_per_second;
        let scale = 10.0_f64.powf(audio.gain_db() / 20.0) as f32 / 127.0;
        for column in 0..rect.width().ceil() as u32 {
            let x = rect.left() + column as f32;
            let next = (x + 1.0).min(rect.right());
            let from = bucket(x).floor() as usize;
            let to = (bucket(next).ceil() as usize).min(peaks.min_max.len());
            if from >= to {
                break;
            }
            let [min, max] = peaks.min_max[from..to]
                .iter()
                .fold([127, -127], |[lo, hi], &[min, max]| {
                    [lo.min(min), hi.max(max)]
                });
            let center = f32::midpoint(x, next);
            let gain = scale * gain_at(center);
            let y = |sample| {
                rect.center().y - (f32::from(sample) * gain).clamp(-1.0, 1.0) * rect.height() / 2.0
            };
            painter.vline(center, y(max)..=y(min), (1.0, color));
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Trim {
    length: Ticks,
    pub(super) span: Ticks,
    seconds: f64,
    error: Option<&'static str>,
}

impl Trim {
    pub(super) fn at(
        clip: &Clip,
        start: Ticks,
        minimum: Ticks,
        tempo: f64,
    ) -> Result<Option<Self>, ValueError> {
        let Some(audio) = clip.audio() else {
            return Ok(None);
        };
        let delta = start.checked_sub(clip.start())?;
        let length = clip.length().checked_sub(delta)?;
        let span = if clip.span() < clip.length() {
            // Trimming the source start must not uncover audio beyond the right trim.
            clip.span().checked_sub(delta)?
        } else {
            clip.span_with_length(length)
        };
        let seconds = audio.offset() + delta.beats() * audio.source_seconds_per_beat(tempo);
        // Repeated trims can leave sub-nanosecond residue when returning to zero.
        let seconds = if seconds.abs() < SOURCE_ROUNDOFF_SECONDS {
            0.0
        } else {
            seconds
        };
        let error = if start < Ticks::ZERO || seconds < 0.0 {
            Some("past the start of the source or timeline")
        } else if delta > Ticks::ZERO && length.min(span) < minimum {
            Some("below the minimum clip length")
        } else if seconds >= audio.seconds() {
            Some("past the end of the source")
        } else {
            None
        };
        Ok(Some(Self {
            length,
            span,
            seconds,
            error,
        }))
    }

    pub(super) const fn allowed(&self) -> bool {
        self.error.is_none()
    }

    pub(super) fn action(self, clip: &Clip, track: &str, start: Ticks) -> Option<TimelineAction> {
        if start == clip.start() {
            return None;
        }
        if let Some(error) = self.error {
            return Some(TimelineAction::Refused(format!(
                "Cannot trim {} {error}.",
                clip.id()
            )));
        }
        let id = clip.id().to_owned();
        let movement = Command::ClipMove {
            clip: id.clone(),
            start,
            track: None,
        };
        let mut commands = vec![Command::ClipLength {
            clip: id.clone(),
            length: self.length,
        }];
        if clip.span() < clip.length() {
            commands.push(Command::ClipSpan {
                clip: id.clone(),
                span: self.span,
            });
        }
        // Shrink before moving right, or move left before growing, to avoid transient overlap.
        if start > clip.start() {
            commands.push(movement);
        } else {
            commands.insert(0, movement);
        }
        commands.push(offset(clip, self.seconds));
        Some(TimelineAction::Run(
            Request::Batch((1..).zip(commands).collect()),
            AfterCommand::FollowClip {
                anchor: ClipAnchor { id, start },
                track: track.to_owned(),
            },
        ))
    }
}
