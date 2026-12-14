use std::collections::BTreeSet;

use ff_core::{
    Clip, Command, CommandError, Document, Outcome, Project, Ticks, TrackKey, TrackKind,
};
use ff_engine::Request;

use super::{AfterCommand, ClipAnchor, Clipboard, TimeRange, Timeline, TimelineAction};

pub(super) struct IsolatedSlices {
    pub(super) splits: Vec<Command>,
    pub(super) slices: Vec<(usize, String, Clip)>,
}

pub(super) fn isolate_range(
    project: &Project,
    range: &TimeRange,
) -> Result<IsolatedSlices, CommandError> {
    let mut doc = Document::new(project.clone());
    isolate_on(&mut doc, range)
}

fn isolate_on(doc: &mut Document, range: &TimeRange) -> Result<IsolatedSlices, CommandError> {
    let targets: Vec<_> = doc
        .project()
        .tracks()
        .iter()
        .enumerate()
        .filter(|(_, track)| range.tracks.contains(&track.key()))
        .flat_map(|(lane, track)| {
            track
                .clips()
                .iter()
                .filter(|clip| clip.end() > range.start && clip.start() < range.end)
                .map(move |clip| (lane, clip.id().to_owned(), clip.start(), clip.end()))
        })
        .collect();
    let mut splits = Vec::new();
    let mut slices = Vec::new();
    for (lane, id, start, end) in targets {
        let mut slice_id = id;
        if start < range.start {
            let cmd = Command::ClipSplit {
                clip: slice_id,
                beat: range.start,
            };
            let Outcome::ClipSplit { right, .. } = doc.execute(cmd.clone())? else {
                return Err(CommandError::new(
                    "invalid_split",
                    "clip split did not produce a right clip.",
                    "Try splitting again.",
                ));
            };
            splits.push(cmd);
            slice_id = right;
        }
        if range.end < end {
            let cmd = Command::ClipSplit {
                clip: slice_id.clone(),
                beat: range.end,
            };
            doc.execute(cmd.clone())?;
            splits.push(cmd);
        }
        let (_, isolated) = doc.project().clip(&slice_id)?;
        slices.push((lane, slice_id, isolated.clone()));
    }
    Ok(IsolatedSlices { splits, slices })
}

pub(super) fn clear_span_on(
    doc: &mut Document,
    range: &TimeRange,
) -> Result<Vec<Command>, CommandError> {
    let isolated = isolate_on(doc, range)?;
    if isolated.slices.is_empty() {
        return Ok(Vec::new());
    }
    let remove = Command::ClipRemove {
        clip: isolated.slices.into_iter().map(|(_, id, _)| id).collect(),
    };
    doc.execute(remove.clone())?;
    let mut commands = isolated.splits;
    commands.push(remove);
    Ok(commands)
}

pub(super) fn clear_targets(
    project: &Project,
    targets: &[(TrackKey, Ticks, Ticks)],
) -> Result<Vec<Command>, CommandError> {
    let mut doc = Document::new(project.clone());
    let mut commands = Vec::new();
    for &(track, start, end) in targets {
        let range = TimeRange {
            start,
            end,
            tracks: [track].into(),
        };
        commands.extend(clear_span_on(&mut doc, &range)?);
    }
    Ok(commands)
}

pub(super) fn request_for(commands: Vec<Command>) -> Option<Request> {
    let mut iter = commands.into_iter();
    let first = iter.next()?;
    let Some(second) = iter.next() else {
        return Some(first.into());
    };
    Some(Request::Batch(
        [first, second]
            .into_iter()
            .chain(iter)
            .enumerate()
            .map(|(line, command)| (line + 1, command))
            .collect(),
    ))
}

pub(super) fn clip_kind(clip: &Clip) -> TrackKind {
    if clip.audio().is_some() {
        TrackKind::Audio
    } else {
        TrackKind::Notes
    }
}

impl Timeline {
    pub(super) fn split_range(
        &mut self,
        project: &Project,
        range: &TimeRange,
    ) -> Option<TimelineAction> {
        let isolated = match isolate_range(project, range) {
            Ok(isolated) => isolated,
            Err(error) => return Some(TimelineAction::Refused(error.message().to_owned())),
        };
        let (first_lane, first_id, first_clip) = isolated.slices.first()?;
        let track = project.tracks()[*first_lane].id().to_owned();
        let anchor = ClipAnchor {
            id: first_id.clone(),
            start: first_clip.start(),
        };
        let ids: BTreeSet<String> = isolated
            .slices
            .into_iter()
            .map(|(_, id, _)| id)
            .collect();
        let Some(request) = request_for(isolated.splits) else {
            self.select_clips(ids, anchor);
            return Some(TimelineAction::FocusTimeline);
        };
        Some(TimelineAction::Run(
            request,
            AfterCommand::SelectClips { ids, anchor, track },
        ))
    }

    pub(super) fn remove_range(
        &self,
        project: &Project,
        range: &TimeRange,
    ) -> Option<TimelineAction> {
        let isolated = match isolate_range(project, range) {
            Ok(isolated) => isolated,
            Err(error) => return Some(TimelineAction::Refused(error.message().to_owned())),
        };
        if isolated.slices.is_empty() {
            return None;
        }
        let mut commands = isolated.splits;
        commands.push(Command::ClipRemove {
            clip: isolated.slices.into_iter().map(|(_, id, _)| id).collect(),
        });
        request_for(commands)
            .map(|request| TimelineAction::Run(request, AfterCommand::ClearTimeRange))
    }

    pub(super) fn mute_range(
        &self,
        project: &Project,
        range: &TimeRange,
    ) -> Option<TimelineAction> {
        let isolated = match isolate_range(project, range) {
            Ok(isolated) => isolated,
            Err(error) => return Some(TimelineAction::Refused(error.message().to_owned())),
        };
        if isolated.slices.is_empty() {
            return None;
        }
        let mut commands = isolated.splits;
        commands.extend(
            isolated
                .slices
                .into_iter()
                .map(|(_, clip, _)| Command::ClipMute { clip, on: None }),
        );
        request_for(commands).map(|request| TimelineAction::Run(request, AfterCommand::KeepRange))
    }

    pub(super) fn duplicate_range(
        &self,
        project: &Project,
        range: &TimeRange,
    ) -> Option<TimelineAction> {
        let isolated = match isolate_range(project, range) {
            Ok(isolated) => isolated,
            Err(error) => return Some(TimelineAction::Refused(error.message().to_owned())),
        };
        if isolated.slices.is_empty() {
            return None;
        }
        let delta = match range.end.checked_sub(range.start) {
            Ok(delta) => delta,
            Err(error) => return Some(TimelineAction::Refused(error.to_string())),
        };
        let dest_end = match range.end.checked_add(delta) {
            Ok(end) => end,
            Err(error) => return Some(TimelineAction::Refused(error.to_string())),
        };
        let dest = TimeRange {
            start: range.end,
            end: dest_end,
            tracks: range.tracks.clone(),
        };
        let mut doc = Document::new(project.clone());
        let mut commands = match clear_span_on(&mut doc, &dest) {
            Ok(commands) => commands,
            Err(error) => return Some(TimelineAction::Refused(error.message().to_owned())),
        };
        for (lane, _, clip) in isolated.slices {
            let start = match clip.start().checked_add(delta) {
                Ok(start) => start,
                Err(error) => return Some(TimelineAction::Refused(error.to_string())),
            };
            commands.push(Command::ClipCopy {
                clip: clip.id().to_owned(),
                start,
                track: Some(project.tracks()[lane].id().to_owned()),
                snapshot: Some(Box::new(clip)),
            });
        }
        request_for(commands)
            .map(|request| TimelineAction::Run(request, AfterCommand::SelectTimeRange(dest)))
    }

    pub(super) fn cut_range(&self, project: &Project, range: &TimeRange) -> TimelineAction {
        let isolated = match isolate_range(project, range) {
            Ok(isolated) => isolated,
            Err(error) => return TimelineAction::Refused(error.message().to_owned()),
        };
        if isolated.slices.is_empty() {
            return TimelineAction::Refused("Select a clip first.".into());
        }
        let clips = isolated
            .slices
            .iter()
            .map(|(lane, _, clip)| (*lane, clip.clone()))
            .collect();
        let mut commands = isolated.splits;
        commands.push(Command::ClipRemove {
            clip: isolated.slices.into_iter().map(|(_, id, _)| id).collect(),
        });
        let Some(request) = request_for(commands) else {
            return TimelineAction::Refused("Select a clip first.".into());
        };
        TimelineAction::Run(request, AfterCommand::Cut(Clipboard(clips)))
    }
}
