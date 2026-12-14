use std::{collections::BTreeSet, sync::Arc};

use egui::{CursorIcon, Event, Modifiers, MouseWheelUnit, PointerButton, Rect, Response, Ui};
use ff_core::{CLIP_LOOPS, Clip, Command, Project, Ticks, Track, TrackKey, TrackKind, ValueError};
use ff_engine::Request;

use super::{
    ClipAnchor, Clipboard, TimeRange, Timeline,
    audio::{self, FadeEdit, Trim},
    range,
    view::{ClipPart, Hit, Rows, View, clip_at},
};
use crate::keys::TimelineShortcut as Shortcut;

pub(crate) enum TimelineAction {
    Run(Request, AfterCommand),
    SeekIfStopped(Command),
    Copy(Clipboard),
    Prompt(String, Option<String>),
    SearchParams(String),
    Refused(String),
    FocusRoll,
    FocusTimeline,
    Point {
        track: String,
        next: PointAction,
    },
    ImportAudio {
        track: Option<TrackKey>,
        start: Ticks,
    },
}

pub(crate) enum PointAction {
    Stay,
    Seek(Command),
    Add(Ticks),
    EditAutomation(Result<Command, &'static str>),
    AudioClip(String),
    FocusRoll,
}

pub(crate) enum AfterCommand {
    Stay,
    KeepRange,
    ClearTimeRange,
    SelectTimeRange(TimeRange),
    SelectClips {
        ids: BTreeSet<String>,
        anchor: ClipAnchor,
        track: String,
    },
    Cut(Clipboard),
    Paste(String),
    FocusRoll,
    FollowBar {
        bar: u64,
        anchor: Option<ClipAnchor>,
    },
    SelectTrack(String),
    FollowBreakpoint(Ticks),
    FollowClip {
        anchor: ClipAnchor,
        track: String,
    },
}

#[derive(Debug)]
pub(super) struct Drag {
    clip: String,
    track: String,
    grab: f64,
    part: ClipPart,
}

#[derive(Debug)]
pub(super) struct RangeDrag {
    anchor_beat: f64,
    anchor_track: TrackKey,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Preview {
    pub(super) lane: usize,
    pub(super) start: Ticks,
    span: Ticks,
    pub(super) end: f64,
    pub(super) allowed: bool,
    pub(super) duplicate: bool,
    trim: Option<Trim>,
    pub(super) fade: Option<FadeEdit>,
}

impl Drag {
    fn source<'a>(&self, tracks: &'a [Arc<Track>]) -> Option<(usize, &'a Clip)> {
        let lane = tracks.iter().position(|track| track.id() == self.track)?;
        let clip = clip_at(&tracks[lane], self.grab).filter(|clip| clip.id() == self.clip)?;
        Some((lane, clip))
    }

    fn preview(
        &self,
        tracks: &[Arc<Track>],
        target: Option<usize>,
        beat: f64,
        mods: Modifiers,
        tempo: f64,
    ) -> Option<Preview> {
        let (source, clip) = self.source(tracks)?;
        let duplicate = self.part == ClipPart::TitleStrip && mods.alt;
        let step = if mods.ctrl { 1.0 } else { Ticks::BAR.beats() };
        let snap = |beats: f64| (beats / step).round() * step;
        let delta = beat - self.grab;
        let mut start = clip.start();
        let mut span = clip.span();
        let mut trim = None;
        let mut fade = None;
        let lane = match self.part {
            ClipPart::Fade(side) => {
                fade = Some(side.drag(clip, delta, step)?);
                source
            }
            ClipPart::TitleStrip => {
                if delta.abs() >= f64::EPSILON {
                    start = Ticks::try_from(snap(start.beats() + delta)).ok()?;
                }
                target?
            }
            ClipPart::Body => return None,
            ClipPart::LeftEdge => {
                start = Ticks::try_from(clip.start().beats() + snap(delta)).ok()?;
                let change = Trim::at(clip, start, Ticks::try_from(step).ok()?, tempo).ok()??;
                span = change.span;
                trim = Some(change);
                source
            }
            ClipPart::RightEdge => {
                if delta.abs() >= f64::EPSILON {
                    let snapped = Ticks::try_from(snap(span.beats() + delta).max(step)).ok()?;
                    span = if delta < 0.0 {
                        span.min(snapped)
                    } else {
                        span.max(snapped)
                    };
                }
                source
            }
        };
        let end = start.beats() + span.beats();
        let clips = tracks[lane].clips();
        let first = clips.partition_point(|other| other.end() <= start);
        let end_tick = Ticks::try_from(end).ok();
        let overlaps = clips[first..]
            .iter()
            .take_while(|other| {
                end_tick.map_or_else(|| other.start().beats() < end, |end| other.start() < end)
            })
            .any(|other| duplicate || other.id() != self.clip);
        Some(Preview {
            lane,
            start,
            span,
            end,
            allowed: start >= Ticks::ZERO
                && (self.part != ClipPart::RightEdge || span <= Clip::max_span(clip.length()))
                && !overlaps
                && trim.as_ref().is_none_or(Trim::allowed)
                && tracks[lane].kind() == tracks[source].kind(),
            duplicate,
            trim,
            fade,
        })
    }

    fn finish(self, tracks: &[Arc<Track>], preview: Preview) -> Option<TimelineAction> {
        let track = tracks[preview.lane].id();
        let (_, clip) = self.source(tracks)?;
        if let Some(trim) = preview.trim {
            return (preview.allowed || !trim.allowed())
                .then(|| trim.action(clip, track, preview.start))
                .flatten();
        }
        if !preview.allowed {
            return None;
        }
        if let Some(fade) = preview.fade {
            return fade.command(clip).map(TimelineAction::run);
        }
        if self.part == ClipPart::RightEdge {
            return (preview.span != clip.span()).then(|| {
                TimelineAction::run(Command::ClipSpan {
                    clip: self.clip,
                    span: preview.span,
                })
            });
        }
        if preview.duplicate {
            return Some(TimelineAction::run(Command::ClipCopy {
                clip: self.clip,
                start: preview.start,
                track: (track != self.track).then(|| track.to_owned()),
                snapshot: None,
            }));
        }
        if track == self.track && preview.start == clip.start() {
            return None;
        }
        Some(TimelineAction::Run(
            Command::ClipMove {
                clip: self.clip.clone(),
                start: preview.start,
                track: (track != self.track).then(|| track.to_owned()),
            }
            .into(),
            AfterCommand::FollowClip {
                anchor: ClipAnchor {
                    id: self.clip,
                    start: preview.start,
                },
                track: track.to_owned(),
            },
        ))
    }
}

impl TimelineAction {
    pub(super) fn run(command: Command) -> Self {
        Self::Run(command.into(), AfterCommand::Stay)
    }
}

impl Timeline {
    pub(crate) fn key(
        &mut self,
        shortcut: Shortcut,
        project: &Project,
        selected: Option<&str>,
        playhead: f64,
    ) -> Result<Option<TimelineAction>, ValueError> {
        match shortcut {
            Shortcut::Move(step) if self.in_automation_mode() => {
                let beat = self.cursor_beat() + f64::from(step) * Ticks::BAR.beats();
                self.follow_automation_cursor(Ticks::try_from(beat.max(0.0))?);
                Ok(None)
            }
            Shortcut::MoveBeat(step) => {
                let beat = self.cursor_beat() + f64::from(step);
                self.follow_automation_cursor(Ticks::try_from(beat.max(0.0))?);
                Ok(None)
            }
            Shortcut::JumpPoint(step) => {
                if let Some(track) = selected.and_then(|id| project.track(id).ok()) {
                    self.jump_point(project, track, step);
                }
                Ok(None)
            }
            Shortcut::Move(step) => {
                self.follow_bar(self.offset_bar(step), None);
                Ok(None)
            }
            Shortcut::Zoom(factor) => {
                let x = self.view.x_of(self.cursor_beat());
                self.view.zoom(x, factor);
                Ok(None)
            }
            Shortcut::Seek => seek(View::bar_of(self.cursor_beat()))
                .map(|command| Some(TimelineAction::run(command))),
            Shortcut::AutomationMode => {
                if self.in_automation_mode() {
                    self.leave_automation_mode();
                } else {
                    self.follow_automation_cursor(Ticks::try_from(self.cursor_beat())?);
                    self.cancel_drag();
                    self.time_range = None;
                }
                Ok(None)
            }
            Shortcut::NextAutomationTarget => {
                if self.in_automation_mode()
                    && let Some(track) = selected.and_then(|id| project.track(id).ok())
                {
                    self.next_target(project, track);
                }
                Ok(None)
            }
            Shortcut::SearchAutomationParams if self.in_automation_mode() => Ok(Some(
                selected
                    .and_then(|id| project.track(id).ok())
                    .filter(|track| crate::param_catalog::sources(track).next().is_some())
                    .map_or_else(
                        || {
                            TimelineAction::Refused(
                                "Select a track with a CLAP instrument or insert first.".into(),
                            )
                        },
                        |track| TimelineAction::SearchParams(track.id().to_owned()),
                    ),
            )),
            Shortcut::Automation(edit) => {
                let Some(track) = selected.and_then(|id| project.track(id).ok()) else {
                    return Ok(Some(TimelineAction::Refused(
                        "Select a track first.".into(),
                    )));
                };
                self.automation_edit(project, track, edit).map(Some)
            }
            _ if self.in_automation_mode() => Ok(None),
            Shortcut::ImportAudio => {
                let track = selected
                    .and_then(|id| project.track(id).ok())
                    .filter(|track| track.kind() == TrackKind::Audio)
                    .map(Track::key);
                Ok(Some(TimelineAction::ImportAudio {
                    track,
                    start: Ticks::try_from(self.cursor_beat())?,
                }))
            }
            edit if self.time_range.is_some()
                && matches!(
                    edit,
                    Shortcut::SplitClips | Shortcut::Remove | Shortcut::MuteClips | Shortcut::Copy
                ) =>
            {
                Ok(self.range_key(edit, project))
            }
            Shortcut::SplitClips => self.split_at_playhead(project.tracks(), selected, playhead),
            edit => self.edit_key(edit, project.tracks(), selected, project.tempo()),
        }
    }

    fn split_at_playhead(
        &self,
        tracks: &[Arc<Track>],
        selected: Option<&str>,
        playhead: f64,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let beat = Ticks::try_from(playhead)?;
        let index = tracks.iter().position(|track| Some(track.id()) == selected);
        Ok(Self::clip_edits(
            self.selected_clips(tracks, index)
                .into_iter()
                .filter(|(_, clip)| clip.start() < beat && beat < clip.end())
                .map(|(_, clip)| Command::ClipSplit {
                    clip: clip.id().to_owned(),
                    beat,
                }),
        ))
    }

    fn range_key(&mut self, shortcut: Shortcut, project: &Project) -> Option<TimelineAction> {
        let range = self.time_range.clone()?;
        match shortcut {
            Shortcut::SplitClips => range::split_range(self, project, &range),
            Shortcut::Remove => range::remove_range(project, &range),
            Shortcut::MuteClips => range::mute_range(project, &range),
            Shortcut::Copy => range::duplicate_range(project, &range),
            _ => None,
        }
    }

    fn edit_key(
        &self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        selected: Option<&str>,
        tempo: f64,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let index = tracks.iter().position(|track| Some(track.id()) == selected);
        if matches!(shortcut, Shortcut::MuteClips) {
            return Ok(self.mute_clips(tracks, index));
        }
        let Some(index) = index else { return Ok(None) };
        let track = &tracks[index];
        let clip = self.chosen_clip(track);
        if matches!(shortcut, Shortcut::Enter) {
            return self.enter(track, clip);
        }
        let Some(clip) = clip else { return Ok(None) };
        let action = match shortcut {
            Shortcut::Remove => TimelineAction::run(Command::ClipRemove {
                clip: vec![clip.id().to_owned()],
            }),
            Shortcut::MoveClip(step) if step > 0 || clip.start() != Ticks::ZERO => {
                let start = offset_by_bars(clip.start(), step)?;
                TimelineAction::Run(
                    Command::ClipMove {
                        clip: clip.id().to_owned(),
                        start,
                        track: None,
                    }
                    .into(),
                    AfterCommand::FollowBar {
                        bar: self.offset_bar(step),
                        anchor: self.anchored_clip(track).map(|clip| ClipAnchor {
                            id: clip.id().to_owned(),
                            start,
                        }),
                    },
                )
            }
            Shortcut::MoveClipTrack(step) => {
                let neighbor = index
                    .checked_add_signed(isize::from(step))
                    .and_then(|next| tracks.get(next));
                let Some(neighbor) = neighbor else {
                    return Ok(None);
                };
                let track = neighbor.id().to_owned();
                TimelineAction::Run(
                    Command::ClipMove {
                        clip: clip.id().to_owned(),
                        start: clip.start(),
                        track: Some(track.clone()),
                    }
                    .into(),
                    AfterCommand::SelectTrack(track),
                )
            }
            Shortcut::Copy => TimelineAction::Run(
                Command::ClipCopy {
                    clip: clip.id().to_owned(),
                    start: clip.end(),
                    track: None,
                    snapshot: None,
                }
                .into(),
                AfterCommand::FollowBar {
                    bar: first_copy_bar(clip),
                    anchor: None,
                },
            ),
            Shortcut::AudioGain | Shortcut::AudioFade | Shortcut::AudioCrossfade => {
                return Ok(audio::edit_prompt(clip, shortcut));
            }
            Shortcut::StepAudioGain(step) => {
                return Ok(audio::step_gain(clip, step).map(TimelineAction::run));
            }
            Shortcut::TrimStart(step) if clip.audio().is_some() => {
                let start = offset_by_bars(clip.start(), step)?;
                return Ok(Trim::at(clip, start, Ticks::BAR, tempo)?
                    .and_then(|trim| trim.action(clip, track.id(), start)));
            }
            Shortcut::Resize(step) if step > 0 || clip.length() > Ticks::BAR => {
                TimelineAction::run(Command::ClipLength {
                    clip: clip.id().to_owned(),
                    length: offset_by_bars(clip.length(), step)?,
                })
            }
            Shortcut::Repeat(step) => {
                let count = clip.loops().saturating_add_signed(i32::from(step));
                if !CLIP_LOOPS.contains(&count) {
                    return Ok(None);
                }
                TimelineAction::run(Command::ClipLoop {
                    clip: clip.id().to_owned(),
                    count,
                })
            }
            Shortcut::SongLoop => TimelineAction::run(Command::LoopSet {
                start: clip.start(),
                end: clip.end(),
            }),
            _ => return Ok(None),
        };
        Ok(Some(action))
    }

    fn mute_clips(&self, tracks: &[Arc<Track>], selected: Option<usize>) -> Option<TimelineAction> {
        Self::clip_edits(
            self.selected_clips(tracks, selected)
                .into_iter()
                .map(|(_, clip)| Command::ClipMute {
                    clip: clip.id().to_owned(),
                    on: None,
                }),
        )
    }

    fn clip_edits(mut edits: impl Iterator<Item = Command>) -> Option<TimelineAction> {
        let first = edits.next()?;
        let Some(second) = edits.next() else {
            return Some(TimelineAction::run(first));
        };
        Some(TimelineAction::Run(
            Request::Batch(
                [first, second]
                    .into_iter()
                    .chain(edits)
                    .enumerate()
                    .map(|(line, command)| (line + 1, command))
                    .collect(),
            ),
            AfterCommand::Stay,
        ))
    }

    fn enter(
        &self,
        track: &Track,
        clip: Option<&Clip>,
    ) -> Result<Option<TimelineAction>, ValueError> {
        if track.kind() == TrackKind::Audio {
            return Ok(clip.map(audio_roll_refused));
        }
        if clip.is_some() {
            return Ok(Some(TimelineAction::FocusRoll));
        }
        Ok(Some(TimelineAction::Run(
            Command::ClipAdd {
                track: track.id().to_owned(),
                start: Ticks::try_from(View::beat_of_bar(self.bar))?,
                length: Ticks::BAR,
            }
            .into(),
            AfterCommand::FocusRoll,
        )))
    }

    fn offset_bar(&self, step: i8) -> u64 {
        self.bar.saturating_add_signed(i64::from(step)).max(1)
    }

    pub(crate) fn follow_bar(&mut self, bar: u64, anchor: Option<ClipAnchor>) {
        self.bar = bar;
        self.clip_selection = None;
        self.time_range = None;
        self.clip_anchor = anchor;
        self.view.show_bar(bar, self.width);
    }

    pub(crate) fn follow_clip(&mut self, anchor: ClipAnchor) {
        self.bar = View::bar_of(anchor.start.beats());
        self.clip_selection = None;
        self.time_range = None;
        self.clip_anchor = Some(anchor);
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some() || self.range_drag.is_some() || self.breakpoint_drag.is_some()
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.preview = None;
        let clip = self.drag.take().is_some();
        let range = self.range_drag.take().is_some();
        if range {
            self.time_range = None;
        }
        self.breakpoint_drag.take().is_some() || clip || range
    }

    pub(crate) fn pointer(
        &mut self,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
        project: &Project,
    ) -> Result<Option<TimelineAction>, ValueError> {
        if self.in_automation_mode() {
            return self.automation_pointer(response, rows, tracks, project);
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = response.ctx.input(|input| input.pointer.press_origin())
            && let Some(Hit::Lane {
                index,
                beat,
                clip: Some((clip, part)),
            }) = self.view.hit_test(response.rect, rows, tracks, origin)
        {
            if part == ClipPart::Body {
                self.clip_selection = None;
                self.clip_anchor = None;
                self.time_range = None;
                self.range_drag = Some(RangeDrag {
                    anchor_beat: beat,
                    anchor_track: tracks[index].key(),
                });
            } else {
                self.time_range = None;
                self.drag = Some(Drag {
                    clip: clip.id().to_owned(),
                    track: tracks[index].id().to_owned(),
                    grab: beat,
                    part,
                });
            }
        }
        if self.range_drag.is_some() {
            return Ok(self.range_drag_pointer(response, rows, tracks));
        }
        if self.drag.is_some() {
            return Ok(self.drag_pointer(response, rows, tracks, project.tempo()));
        }
        if let Some(point) = response.hover_pos()
            && let Some(Hit::Lane {
                clip: Some((_, ClipPart::LeftEdge | ClipPart::RightEdge | ClipPart::Fade(_))),
                ..
            }) = self.view.hit_test(response.rect, rows, tracks, point)
        {
            response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.click(response, rows, tracks)
    }

    fn range_drag_pointer(
        &mut self,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
    ) -> Option<TimelineAction> {
        let drag = self.range_drag.as_ref()?;
        let (mods, down) = response
            .ctx
            .input(|input| (input.modifiers, input.pointer.primary_down()));
        if let Some(point) = response.interact_pointer_pos() {
            self.time_range = range_from_drag(
                drag,
                self.view,
                response.rect,
                rows,
                tracks,
                point,
                mods,
            );
        }
        if response.drag_stopped_by(PointerButton::Primary) {
            self.range_drag = None;
            return self.time_range.is_some().then_some(TimelineAction::FocusTimeline);
        }
        if !down {
            self.cancel_drag();
        }
        None
    }

    fn drag_pointer(
        &mut self,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
        tempo: f64,
    ) -> Option<TimelineAction> {
        let drag = self.drag.as_ref()?;
        let (mods, down) = response
            .ctx
            .input(|input| (input.modifiers, input.pointer.primary_down()));
        if drag.part != ClipPart::TitleStrip {
            response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if mods.alt {
            response.ctx.set_cursor_icon(CursorIcon::Copy);
        }
        self.preview = response.interact_pointer_pos().and_then(|point| {
            let target = match self.view.hit_test(response.rect, rows, tracks, point) {
                Some(Hit::Lane { index, .. }) => Some(index),
                _ => None,
            };
            let beat = self.view.beat_at(point.x - response.rect.left());
            drag.preview(tracks, target, beat, mods, tempo)
        });
        if response.drag_stopped_by(PointerButton::Primary) {
            return self.drag.take()?.finish(tracks, self.preview.take()?);
        }
        if !down {
            self.cancel_drag();
        }
        None
    }

    // Apply zoom and time pan here; return vertical pan in track rows.
    pub(crate) fn wheel(&mut self, ui: &Ui, pane: Rect, geometry: Rows) -> f64 {
        if geometry.track <= 0.0 {
            return 0.0;
        }
        ui.input(|input| {
            let Some(point) = input.pointer.hover_pos() else {
                return 0.0;
            };
            if self.dragging() || input.pointer.primary_down() {
                return 0.0;
            }
            let x = (point.x - pane.left()).max(0.0);
            let mut rows = 0.0;
            for event in &input.events {
                let Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } = event
                else {
                    continue;
                };
                let vertical = delta.y.abs() >= delta.x.abs();
                if !modifiers.ctrl && !modifiers.shift {
                    let vertical_rows = delta.y
                        * match unit {
                            MouseWheelUnit::Point => 1.0 / geometry.track,
                            MouseWheelUnit::Line => 1.0,
                            MouseWheelUnit::Page => geometry.count(pane.height()) as f32,
                        };
                    if modifiers.alt {
                        self.row_scale =
                            (self.row_scale * (vertical_rows / 4.0).exp2()).clamp(0.5, 2.0);
                        continue;
                    }
                    if vertical {
                        rows -= f64::from(vertical_rows);
                        continue;
                    }
                }
                let row_height = f64::from(geometry.ruler);
                let amount = if modifiers.ctrl || vertical {
                    delta.y
                } else {
                    delta.x
                };
                let points = f64::from(amount)
                    * match unit {
                        MouseWheelUnit::Point => 1.0,
                        MouseWheelUnit::Line => row_height,
                        MouseWheelUnit::Page => f64::from(self.width),
                    };
                if modifiers.ctrl {
                    self.view.zoom(x, (points / (4.0 * row_height)).exp2());
                } else {
                    self.view.scroll(-points);
                }
            }
            rows
        })
    }

    fn click(
        &mut self,
        response: &Response,
        rows: Rows,
        tracks: &[Arc<Track>],
    ) -> Result<Option<TimelineAction>, ValueError> {
        let pane = response.rect;
        let Some(point) = response
            .interact_pointer_pos()
            .filter(|&point| pane.is_positive() && pane.contains(point))
        else {
            return Ok(None);
        };
        let action = match self.view.hit_test(pane, rows, tracks, point) {
            Some(Hit::Ruler { bar }) if response.clicked_by(PointerButton::Primary) => {
                self.time_range = None;
                TimelineAction::run(seek(bar)?)
            }
            Some(Hit::Lane { index, beat, clip })
                if response.clicked_by(PointerButton::Primary) =>
            {
                self.time_range = None;
                self.bar = View::bar_of(beat);
                let extend = response.ctx.input(|input| input.modifiers.shift);
                let double = !extend && response.double_clicked_by(PointerButton::Primary);
                let clip = clip.map(|(clip, _)| clip);
                if let Some(clip) = clip.filter(|_| extend) {
                    let selection = self.clip_selection.get_or_insert_with(|| {
                        self.clip_anchor
                            .iter()
                            .map(|anchor| anchor.id.clone())
                            .collect()
                    });
                    if !selection.remove(clip.id()) {
                        selection.insert(clip.id().to_owned());
                    }
                } else {
                    self.clip_selection = None;
                }
                self.clip_anchor = clip.map(|clip| ClipAnchor {
                    id: clip.id().to_owned(),
                    start: clip.start(),
                });
                let next = if !double {
                    PointAction::Seek(seek(self.bar)?)
                } else if let Some(clip) = clip {
                    if clip.audio().is_some() {
                        PointAction::AudioClip(clip.id().to_owned())
                    } else {
                        PointAction::FocusRoll
                    }
                } else if tracks[index].kind() == TrackKind::Audio {
                    PointAction::Stay
                } else {
                    PointAction::Add(Ticks::try_from(self.cursor_beat())?)
                };
                TimelineAction::Point {
                    track: tracks[index].id().to_owned(),
                    next,
                }
            }
            Some(Hit::Lane {
                clip: Some((clip, _)),
                ..
            }) if response.secondary_clicked() => TimelineAction::run(Command::ClipRemove {
                clip: vec![clip.id().to_owned()],
            }),
            None if response.clicked_by(PointerButton::Primary) => {
                self.time_range = None;
                let beat = self.view.beat_at(point.x - pane.left());
                TimelineAction::SeekIfStopped(seek(View::bar_of(beat))?)
            }
            _ => return Ok(None),
        };
        Ok(Some(action))
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped nonnegative row offset maps into visible tracks"
)]
fn range_from_drag(
    drag: &RangeDrag,
    view: View,
    pane: Rect,
    rows: Rows,
    tracks: &[Arc<Track>],
    point: egui::Pos2,
    mods: Modifiers,
) -> Option<TimeRange> {
    if rows.track <= 0.0 || tracks.is_empty() {
        return None;
    }
    let anchor_lane = tracks
        .iter()
        .position(|track| track.key() == drag.anchor_track)?;
    let y = point.y - rows.ruler(pane).bottom();
    let current_lane = if y < 0.0 {
        0
    } else {
        ((y / rows.track) as usize).min(tracks.len() - 1)
    };
    let current_beat = view.beat_at(point.x - pane.left());
    let a = snap_range_beat(drag.anchor_beat, mods)?;
    let b = snap_range_beat(current_beat, mods)?;
    if a == b {
        return None;
    }
    let (low, high) = if anchor_lane <= current_lane {
        (anchor_lane, current_lane)
    } else {
        (current_lane, anchor_lane)
    };
    let tracks: BTreeSet<TrackKey> = tracks[low..=high].iter().map(|track| track.key()).collect();
    Some(TimeRange {
        start: a.min(b),
        end: a.max(b),
        tracks,
    })
}

fn snap_range_beat(beat: f64, mods: Modifiers) -> Option<Ticks> {
    let beat = beat.max(0.0);
    let snapped = if mods.alt {
        beat
    } else {
        let step = if mods.ctrl { 1.0 } else { Ticks::BAR.beats() };
        (beat / step).round() * step
    };
    Ticks::try_from(snapped).ok()
}

fn first_copy_bar(clip: &Clip) -> u64 {
    let start = clip.end().beats();
    let span = clip.span().beats();
    let bar = View::bar_of(start);
    let next = bar.saturating_add(1);
    // An off-grid copy is selectable at the next bar if its span reaches that bar's start.
    if View::beat_of_bar(bar) < start && View::beat_of_bar(next) < start + span {
        next
    } else {
        bar
    }
}

fn audio_roll_refused(clip: &Clip) -> TimelineAction {
    TimelineAction::Refused(format!("{} is an audio clip.", clip.id()))
}

fn offset_by_bars(ticks: Ticks, step: i8) -> Result<Ticks, ValueError> {
    Ticks::try_from(ticks.beats() + f64::from(step) * Ticks::BAR.beats())
}

pub(super) fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
