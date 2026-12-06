//! Map audio-specific timeline gestures to registry edits.

use std::sync::Arc;

use egui::{DroppedFileHandle, Rect, Ui};
use ff_core::{Clip, Command, Ticks, Track, TrackKind, ValueError};
use ff_engine::{Request, media};

use super::{
    ClipAnchor, Timeline, View,
    input::{AfterCommand, TimelineAction},
};

impl Timeline {
    pub(crate) fn drop_files(
        &self,
        ui: &Ui,
        pane: Rect,
        row_height: f32,
        tracks: &[Arc<Track>],
        tempo: f64,
    ) -> Option<TimelineAction> {
        let (index, beat, files) = ui.input_mut(|input| {
            let point = input.pointer.hover_pos()?;
            let (row, beat) = self.view.row_and_beat(pane, row_height, point)?;
            let index = row.checked_sub(1)?;
            if index >= self.lane_count || input.raw.dropped_files.is_empty() {
                return None;
            }
            Some((index, beat, std::mem::take(&mut input.raw.dropped_files)))
        })?;
        let track = tracks
            .get(index)
            .filter(|track| track.kind() == TrackKind::Audio);
        let start = View::beat_of_bar(View::bar_of(beat));
        Some(
            match imports(&files, track.map(|track| track.id()), start, tempo) {
                Ok(request) => TimelineAction::Run(request, AfterCommand::Stay),
                Err(error) => TimelineAction::Refused(error),
            },
        )
    }
}

fn imports(
    files: &[DroppedFileHandle],
    track: Option<&str>,
    mut start: f64,
    tempo: f64,
) -> Result<Request, String> {
    let mut commands = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let path = file.path();
        let file = path
            .to_str()
            .ok_or("The dropped file path is not valid UTF-8.")?;
        let info = media::probe(path).map_err(|error| error.to_string())?;
        let length =
            Ticks::ceil_beats(info.seconds * tempo / 60.0).map_err(|error| error.to_string())?;
        let beat = Ticks::try_from(start).map_err(|error| error.to_string())?;
        commands.push((
            index + 1,
            Command::AudioImport {
                file: file.to_owned(),
                track: track.map(str::to_owned),
                start: Some(beat),
                length: Some(length),
                seconds: None,
                source_stem: None,
            },
        ));
        start = beat.beats() + length.beats();
    }
    Ok(Request::Batch(commands))
}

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
        let delta = start.beats() - clip.start().beats();
        let length = Ticks::try_from(clip.length().beats() - delta)?;
        let seconds = audio.offset() + delta * (60.0 / tempo);
        let error = if start < Ticks::ZERO || seconds < 0.0 {
            Some("past the start of the source or timeline")
        } else if delta > 0.0 && length < minimum {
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
