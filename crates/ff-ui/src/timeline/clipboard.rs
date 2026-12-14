use ff_core::{Clip, Command, Project, Ticks};
use ff_engine::Request;

use super::{AfterCommand, TimeRange, Timeline, TimelineAction, range};
use crate::keys::ClipboardKey;

#[derive(Debug, Default)]
pub(crate) struct Clipboard(pub(super) Vec<(usize, Clip)>);

impl Timeline {
    pub(crate) fn clear_clipboard(&mut self) {
        self.clipboard = Clipboard::default();
        self.clip_selection = None;
        self.clip_anchor = None;
        self.time_range = None;
    }

    pub(crate) fn finish_cut(&mut self, clips: Clipboard) -> String {
        self.clip_selection = None;
        self.clip_anchor = None;
        self.time_range = None;
        self.store_clips(clips, "Cut")
    }

    pub(crate) fn store_clips(&mut self, clips: Clipboard, verb: &str) -> String {
        let message = clip_count(verb, clips.0.len());
        self.clipboard = clips;
        message
    }

    pub(crate) fn clipboard_key(
        &self,
        key: ClipboardKey,
        project: &Project,
        selected: Option<usize>,
        playhead: f64,
    ) -> TimelineAction {
        if matches!(key, ClipboardKey::Paste) {
            return match self.paste_clips(project, selected, playhead) {
                Ok(request) => TimelineAction::Run(
                    request,
                    AfterCommand::Paste(clip_count("Pasted", self.clipboard.0.len())),
                ),
                Err(message) => TimelineAction::Refused(message),
            };
        }
        if let Some(time_range) = &self.time_range {
            if matches!(key, ClipboardKey::Cut) {
                return range::cut_range(project, time_range);
            }
            return match range::isolate_range(project, time_range) {
                Ok(isolated) if !isolated.slices.is_empty() => TimelineAction::Copy(Clipboard(
                    isolated
                        .slices
                        .into_iter()
                        .map(|(lane, _, clip)| (lane, clip))
                        .collect(),
                )),
                Ok(_) => TimelineAction::Refused("Select a clip first.".into()),
                Err(error) => TimelineAction::Refused(error.message().to_owned()),
            };
        }
        let clips: Vec<_> = self
            .selected_clips(project.tracks(), selected)
            .into_iter()
            .map(|(lane, clip)| (lane, clip.clone()))
            .collect();
        if clips.is_empty() {
            return TimelineAction::Refused("Select a clip first.".into());
        }
        if matches!(key, ClipboardKey::Cut) {
            let ids = clips.iter().map(|(_, clip)| clip.id().to_owned()).collect();
            TimelineAction::Run(
                Command::ClipRemove { clip: ids }.into(),
                AfterCommand::Cut(Clipboard(clips)),
            )
        } else {
            TimelineAction::Copy(Clipboard(clips))
        }
    }

    fn paste_clips(
        &self,
        project: &Project,
        selected: Option<usize>,
        playhead: f64,
    ) -> Result<Request, String> {
        let clips = &self.clipboard.0;
        let &(first_lane, _) = clips.first().ok_or("Nothing to paste.")?;
        let first_beat = clips
            .iter()
            .map(|(_, clip)| clip.start())
            .min()
            .ok_or("Nothing to paste.")?;
        let target = self
            .time_range
            .as_ref()
            .and_then(|range| {
                project
                    .tracks()
                    .iter()
                    .position(|track| range.tracks.contains(&track.key()))
            })
            .or(selected)
            .ok_or("Select a track first.")?;
        // Round the playhead once so all clips keep their exact tick offsets.
        let paste_at = match &self.time_range {
            Some(range) => range.start,
            None => Ticks::try_from(playhead).map_err(|error| error.to_string())?,
        };
        let mut planned = Vec::with_capacity(clips.len());
        let mut kinds_match = true;
        for (lane, clip) in clips {
            let track = project
                .tracks()
                .get(target + (lane - first_lane))
                .ok_or("Not enough tracks below the selected track to paste these clips.")?;
            let start = clip
                .start()
                .checked_sub(first_beat)
                .and_then(|offset| paste_at.checked_add(offset))
                .map_err(|error| error.to_string())?;
            let end = start
                .checked_add(clip.span())
                .map_err(|error| error.to_string())?;
            if track.kind() != range::clip_kind(clip) {
                kinds_match = false;
            }
            planned.push((track, start, end, clip));
        }
        let mut commands = if kinds_match {
            let targets = planned.iter().map(|(track, start, end, _)| TimeRange {
                start: *start,
                end: *end,
                tracks: [track.key()].into(),
            });
            range::clear_ranges(project, targets).map_err(|error| error.message().to_owned())?
        } else {
            Vec::new()
        };
        for (track, start, _, clip) in planned {
            commands.push(Command::ClipCopy {
                clip: clip.id().to_owned(),
                start,
                track: Some(track.id().to_owned()),
                snapshot: Some(Box::new(clip.clone())),
            });
        }
        Ok(Request::Batch(
            commands
                .into_iter()
                .enumerate()
                .map(|(line, command)| (line + 1, command))
                .collect(),
        ))
    }
}

fn clip_count(verb: &str, count: usize) -> String {
    let noun = if count == 1 { "clip" } else { "clips" };
    format!("{verb} {count} {noun}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Document;

    #[test]
    fn paste_at_a_half_tick_keeps_adjacent_clips_abutting() {
        let mut doc = Document::new(Project::new("Clipboard"));
        for (name, args) in [
            ("track add", &["Source"][..]),
            ("track add", &["Target"][..]),
            ("clip add", &["t1", "0", "0.3333333333333333"][..]),
            ("clip add", &["t1", "0.3333333333333333", "1"][..]),
        ] {
            doc.execute(Command::parse_text(name, args).unwrap())
                .unwrap();
        }
        let mut timeline = Timeline {
            clip_selection: Some(["c1".into(), "c2".into()].into()),
            ..Timeline::default()
        };
        let playhead = 11.5 / 960.0;
        let TimelineAction::Copy(clips) =
            timeline.clipboard_key(ClipboardKey::Copy, doc.project(), Some(0), playhead)
        else {
            panic!("copy the two selected clips");
        };
        timeline.store_clips(clips, "Copied");
        let TimelineAction::Run(Request::Batch(batch), _) =
            timeline.clipboard_key(ClipboardKey::Paste, doc.project(), Some(1), playhead)
        else {
            panic!("paste both clips");
        };
        doc.execute_numbered_batch(batch).unwrap();
        let left = doc.project().clip("c3").unwrap().1;
        let right = doc.project().clip("c4").unwrap().1;
        assert_eq!(left.start(), Ticks::try_from(12.0 / 960.0).unwrap());
        assert_eq!(left.end(), right.start());
    }
}
