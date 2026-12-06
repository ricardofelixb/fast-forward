//! Map audio clip trims to atomic registry edits.

use ff_core::{Clip, Command, Ticks, ValueError};
use ff_engine::Request;

use super::{
    ClipAnchor,
    input::{AfterCommand, TimelineAction},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Trim {
    pub(super) length: Ticks,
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
        let seconds = audio.offset() + delta.beats() * (60.0 / tempo);
        // Repeated trims can leave sub-nanosecond residue when returning to zero.
        let seconds = if seconds.abs() < 1e-9 { 0.0 } else { seconds };
        let error = if start < Ticks::ZERO || seconds < 0.0 {
            Some("past the start of the source or timeline")
        } else if delta > Ticks::ZERO && length < minimum {
            Some("below the minimum clip length")
        } else if seconds >= audio.seconds() {
            Some("past the end of the source")
        } else {
            None
        };
        Ok(Some(Self {
            length,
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
        let resize = Command::ClipLength {
            clip: id.clone(),
            length: self.length,
        };
        // Shrink before moving right, or move left before growing, to avoid transient overlap.
        let (first, second) = if start > clip.start() {
            (resize, movement)
        } else {
            (movement, resize)
        };
        let commands = [
            first,
            second,
            Command::AudioOffset {
                clip: id.clone(),
                seconds: self.seconds,
            },
        ];
        Some(TimelineAction::Run(
            Request::Batch((1..).zip(commands).collect()),
            AfterCommand::FollowClip {
                anchor: ClipAnchor { id, start },
                track: track.to_owned(),
            },
        ))
    }
}
