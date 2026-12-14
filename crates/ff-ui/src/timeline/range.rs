use std::collections::BTreeSet;

use ff_core::{Clip, Command, CommandError, Document, Outcome, Project, TrackKind};
use ff_engine::Request;

use super::{AfterCommand, ClipAnchor, Clipboard, TimeRange, Timeline, TimelineAction};
use crate::keys::TimelineShortcut as Shortcut;

pub(super) struct IsolatedSlices {
    pub(super) splits: Vec<Command>,
    pub(super) slices: Vec<(usize, String, Clip)>,
}

pub(super) fn isolate_range(
    project: &Project,
    range: &TimeRange,
) -> Result<IsolatedSlices, CommandError> {
    isolate_on(&mut Document::new(project.clone()), range)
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
    let (mut splits, mut slices) = (Vec::new(), Vec::new());
    for (lane, mut id, start, end) in targets {
        if start < range.start {
            let cmd = Command::ClipSplit {
                clip: id,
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
            id = right;
        }
        if range.end < end {
            let cmd = Command::ClipSplit {
                clip: id.clone(),
                beat: range.end,
            };
            doc.execute(cmd.clone())?;
            splits.push(cmd);
        }
        slices.push((lane, id.clone(), doc.project().clip(&id)?.1.clone()));
    }
    Ok(IsolatedSlices { splits, slices })
}

pub(super) fn clear_ranges(
    project: &Project,
    ranges: impl IntoIterator<Item = TimeRange>,
) -> Result<Vec<Command>, CommandError> {
    let mut doc = Document::new(project.clone());
    let mut commands = Vec::new();
    for range in ranges {
        let mut isolated = isolate_on(&mut doc, &range)?;
        if isolated.slices.is_empty() {
            continue;
        }
        let remove = Command::ClipRemove {
            clip: isolated.slices.into_iter().map(|(_, id, _)| id).collect(),
        };
        doc.execute(remove.clone())?;
        commands.append(&mut isolated.splits);
        commands.push(remove);
    }
    Ok(commands)
}

pub(super) fn request_for(commands: impl IntoIterator<Item = Command>) -> Option<Request> {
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

pub(super) fn edit_range(
    timeline: &mut Timeline,
    shortcut: Shortcut,
    project: &Project,
    range: &TimeRange,
) -> Option<TimelineAction> {
    match apply_range_edit(timeline, shortcut, project, range) {
        Ok(action) => action,
        Err(message) => Some(TimelineAction::Refused(message)),
    }
}

fn apply_range_edit(
    timeline: &mut Timeline,
    shortcut: Shortcut,
    project: &Project,
    range: &TimeRange,
) -> Result<Option<TimelineAction>, String> {
    let isolated = isolate_range(project, range).map_err(|e| e.message().to_owned())?;
    if isolated.slices.is_empty() {
        return Ok(None);
    }
    Ok(match shortcut {
        Shortcut::SplitClips => {
            let (first_lane, first_id, first_clip) = &isolated.slices[0];
            let track = project.tracks()[*first_lane].id().to_owned();
            let anchor = ClipAnchor {
                id: first_id.clone(),
                start: first_clip.start(),
            };
            let ids: BTreeSet<String> = isolated.slices.into_iter().map(|(_, id, _)| id).collect();
            if let Some(request) = request_for(isolated.splits) {
                Some(TimelineAction::Run(
                    request,
                    AfterCommand::SelectClips { ids, anchor, track },
                ))
            } else {
                timeline.select_clips(ids, anchor);
                Some(TimelineAction::FocusArrangement)
            }
        }
        Shortcut::Remove => remove_request(isolated)
            .map(|request| TimelineAction::Run(request, AfterCommand::TimeRange(None))),
        Shortcut::MuteClips => {
            let mutes = isolated
                .slices
                .into_iter()
                .map(|(_, clip, _)| Command::ClipMute { clip, on: None });
            request_for(isolated.splits.into_iter().chain(mutes))
                .map(|request| TimelineAction::Run(request, AfterCommand::KeepRange))
        }
        Shortcut::Copy => {
            let delta = range
                .end
                .checked_sub(range.start)
                .map_err(|e| e.to_string())?;
            let dest = TimeRange {
                start: range.end,
                end: range.end.checked_add(delta).map_err(|e| e.to_string())?,
                tracks: range.tracks.clone(),
            };
            let mut commands =
                clear_ranges(project, [dest.clone()]).map_err(|e| e.message().to_owned())?;
            for (lane, _, clip) in isolated.slices {
                commands.push(Command::ClipCopy {
                    clip: clip.id().to_owned(),
                    start: clip.start().checked_add(delta).map_err(|e| e.to_string())?,
                    track: Some(project.tracks()[lane].id().to_owned()),
                    snapshot: Some(Box::new(clip)),
                });
            }
            request_for(commands)
                .map(|request| TimelineAction::Run(request, AfterCommand::TimeRange(Some(dest))))
        }
        _ => None,
    })
}

pub(super) fn cut_range(project: &Project, range: &TimeRange) -> TimelineAction {
    let isolated = match isolate_range(project, range) {
        Ok(isolated) => isolated,
        Err(error) => return TimelineAction::Refused(error.message().to_owned()),
    };
    let clips = isolated
        .slices
        .iter()
        .map(|(lane, _, clip)| (*lane, clip.clone()))
        .collect();
    match remove_request(isolated) {
        Some(request) => TimelineAction::Run(request, AfterCommand::Cut(Clipboard(clips))),
        None => TimelineAction::Refused("Select a clip first.".into()),
    }
}

fn remove_request(mut isolated: IsolatedSlices) -> Option<Request> {
    if isolated.slices.is_empty() {
        return None;
    }
    isolated.splits.push(Command::ClipRemove {
        clip: isolated.slices.into_iter().map(|(_, id, _)| id).collect(),
    });
    request_for(isolated.splits)
}
