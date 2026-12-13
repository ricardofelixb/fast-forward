use ff_core::{Clip, Command, Project, Ticks};
use ff_engine::Request;

use super::{AfterCommand, Timeline, TimelineAction};
use crate::keys::ClipboardKey;

#[derive(Debug, Default)]
pub(crate) struct Clipboard(Vec<(usize, Clip)>);

impl Timeline {
    pub(crate) fn clear_clipboard(&mut self) {
        self.clipboard = Clipboard::default();
        self.clip_selection = None;
        self.clip_anchor = None;
    }

    pub(crate) fn finish_cut(&mut self, clips: Clipboard) -> String {
        self.clip_selection = None;
        self.clip_anchor = None;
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
        let tracks = project.tracks();
        let clips: Vec<_> = if let Some(selection) = &self.clip_selection {
            tracks
                .iter()
                .enumerate()
                .flat_map(|(lane, track)| {
                    track
                        .clips()
                        .iter()
                        .filter(|clip| selection.contains(clip.id()))
                        .map(move |clip| (lane, clip.clone()))
                })
                .collect()
        } else {
            selected
                .and_then(|lane| {
                    self.chosen_clip(&tracks[lane])
                        .map(|clip| (lane, clip.clone()))
                })
                .into_iter()
                .collect()
        };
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
        let target = selected.ok_or("Select a track first.")?;
        // Round the playhead once so all clips keep their exact tick offsets.
        let playhead = Ticks::try_from(playhead).map_err(|error| error.to_string())?;
        let mut commands = Vec::with_capacity(clips.len());
        for (line, (lane, clip)) in clips.iter().enumerate() {
            let track = project
                .tracks()
                .get(target + (lane - first_lane))
                .ok_or("Not enough tracks below the selected track to paste these clips.")?;
            let start = clip
                .start()
                .checked_sub(first_beat)
                .and_then(|offset| playhead.checked_add(offset))
                .map_err(|error| error.to_string())?;
            commands.push((
                line + 1,
                Command::ClipCopy {
                    clip: clip.id().to_owned(),
                    start,
                    track: Some(track.id().to_owned()),
                    snapshot: Some(Box::new(clip.clone())),
                },
            ));
        }
        Ok(Request::Batch(commands))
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
