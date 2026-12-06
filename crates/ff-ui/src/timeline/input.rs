use std::sync::Arc;

use egui::{CursorIcon, Event, MouseWheelUnit, PointerButton, Rect, Response, Ui};
use ff_core::{CLIP_GAIN, CLIP_LOOPS, Clip, Command, Project, Ticks, Track, TrackKind, ValueError};
use ff_engine::Request;

use super::{
    ClipAnchor, Timeline,
    audio::Trim,
    view::{ClipPart, Hit, View, clip_at},
};
use crate::keys::TimelineShortcut as Shortcut;

pub(crate) enum TimelineAction {
    Run(Request, AfterCommand),
    Prompt(String, Option<String>),
    Refused(String),
    FocusRoll,
    Point { track: String, next: PointAction },
}

pub(crate) enum PointAction {
    Stay,
    Add(Ticks),
    AudioClip(String),
    FocusRoll,
}

pub(crate) enum AfterCommand {
    Stay,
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

#[derive(Clone, Copy, Debug)]
pub(super) struct Preview {
    pub(super) lane: usize,
    pub(super) start: Ticks,
    length: Ticks,
    pub(super) end: f64,
    pub(super) allowed: bool,
    trim: Option<Trim>,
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
        alt: bool,
        tempo: f64,
    ) -> Option<Preview> {
        let (source, clip) = self.source(tracks)?;
        let step = if alt { 1.0 } else { Ticks::BAR.beats() };
        let snap = |beats: f64| (beats / step).round() * step;
        let delta = beat - self.grab;
        let mut start = clip.start();
        let mut length = clip.length();
        let mut trim = None;
        let lane = match self.part {
            ClipPart::Body => {
                if delta.abs() >= f64::EPSILON {
                    start = Ticks::try_from(snap(start.beats() + delta)).ok()?;
                }
                target?
            }
            ClipPart::LeftEdge => {
                start = Ticks::try_from(clip.start().beats() + snap(delta)).ok()?;
                let change = Trim::at(clip, start, Ticks::try_from(step).ok()?, tempo).ok()??;
                length = change.length;
                trim = Some(change);
                source
            }
            ClipPart::RightEdge => {
                if delta.abs() >= f64::EPSILON {
                    // The grabbed edge is at the end of the last repeat; length is per pass.
                    length = Ticks::try_from(
                        snap(length.beats() + delta / f64::from(clip.loops())).max(step),
                    )
                    .ok()?;
                }
                source
            }
        };
        let end = length
            .beats()
            .mul_add(f64::from(clip.loops()), start.beats());
        let clips = tracks[lane].clips();
        let first = clips.partition_point(|other| other.end() <= start);
        let end_tick = Ticks::try_from(end).ok();
        let overlaps = clips[first..]
            .iter()
            .take_while(|other| {
                end_tick.map_or_else(|| other.start().beats() < end, |end| other.start() < end)
            })
            .any(|other| other.id() != self.clip);
        Some(Preview {
            lane,
            start,
            length,
            end,
            allowed: start >= Ticks::ZERO
                && !overlaps
                && trim.as_ref().is_none_or(Trim::allowed)
                && tracks[lane].kind() == tracks[source].kind(),
            trim,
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
        if self.part == ClipPart::RightEdge {
            return (preview.length != clip.length()).then(|| {
                TimelineAction::run(Command::ClipLength {
                    clip: self.clip,
                    length: preview.length,
                })
            });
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
        armed: Option<&str>,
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
                if let Some(track) = armed.and_then(|id| project.track(id).ok()) {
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
                }
                Ok(None)
            }
            Shortcut::NextAutomationTarget => {
                if self.in_automation_mode()
                    && let Some(track) = armed.and_then(|id| project.track(id).ok())
                {
                    self.next_target(project, track);
                }
                Ok(None)
            }
            Shortcut::Automation(edit) => {
                let Some(track) = armed.and_then(|id| project.track(id).ok()) else {
                    return Ok(Some(TimelineAction::Refused(
                        "Arm a note track first.".into(),
                    )));
                };
                self.automation_edit(project, track, edit).map(Some)
            }
            _ if self.in_automation_mode() => Ok(None),
            Shortcut::ImportAudio => {
                let track = selected
                    .and_then(|id| project.track(id).ok())
                    .filter(|track| track.kind() == TrackKind::Audio)
                    .map_or_else(String::new, |track| format!(" --track {}", track.id()));
                Ok(Some(TimelineAction::Prompt(
                    format!("audio import{track} --start {}", self.cursor_beat()),
                    None,
                )))
            }
            edit => self.edit_key(edit, project.tracks(), selected, project.tempo()),
        }
    }

    fn edit_key(
        &self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        selected: Option<&str>,
        tempo: f64,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let Some(index) = tracks.iter().position(|track| Some(track.id()) == selected) else {
            return Ok(None);
        };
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
                }
                .into(),
                AfterCommand::FollowBar {
                    bar: first_copy_bar(clip),
                    anchor: None,
                },
            ),
            Shortcut::AudioGain => {
                return Ok(clip.audio().map(|audio| {
                    TimelineAction::Prompt(
                        format!("audio gain {}", clip.id()),
                        Some(audio.gain_db().to_string()),
                    )
                }));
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
        self.clip_anchor = anchor;
        self.view.show_bar(bar, self.width);
    }

    pub(crate) fn follow_clip(&mut self, anchor: ClipAnchor) {
        self.bar = View::bar_of(anchor.start.beats());
        self.clip_anchor = Some(anchor);
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.preview = None;
        self.drag.take().is_some()
    }

    pub(crate) fn pointer(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
        tempo: f64,
    ) -> Result<Option<TimelineAction>, ValueError> {
        if self.in_automation_mode() {
            return self.click(response, row_height, tracks);
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = response.ctx.input(|input| input.pointer.press_origin())
            && let Some(Hit::Lane {
                index,
                beat,
                clip: Some((clip, part)),
            }) = self
                .view
                .hit_test(response.rect, row_height, tracks, origin)
        {
            self.drag = Some(Drag {
                clip: clip.id().to_owned(),
                track: tracks[index].id().to_owned(),
                grab: beat,
                part,
            });
        }
        if self.drag.is_some() {
            return Ok(self.drag_pointer(response, row_height, tracks, tempo));
        }
        if let Some(point) = response.hover_pos()
            && let Some(Hit::Lane {
                clip: Some((_, ClipPart::LeftEdge | ClipPart::RightEdge)),
                ..
            }) = self.view.hit_test(response.rect, row_height, tracks, point)
        {
            response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.click(response, row_height, tracks)
    }

    fn drag_pointer(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
        tempo: f64,
    ) -> Option<TimelineAction> {
        let drag = self.drag.as_ref()?;
        let (alt, down) = response
            .ctx
            .input(|input| (input.modifiers.alt, input.pointer.primary_down()));
        if drag.part != ClipPart::Body {
            response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.preview = response.interact_pointer_pos().and_then(|point| {
            let target = match self.view.hit_test(response.rect, row_height, tracks, point) {
                Some(Hit::Lane { index, .. }) => Some(index),
                _ => None,
            };
            let beat = self.view.beat_at(point.x - response.rect.left());
            drag.preview(tracks, target, beat, alt, tempo)
        });
        if response.drag_stopped_by(PointerButton::Primary) {
            return self.drag.take()?.finish(tracks, self.preview.take()?);
        }
        if !down {
            self.cancel_drag();
        }
        None
    }

    // Apply time gestures here and return any vertical scroll in track rows.
    pub(crate) fn wheel(
        &mut self,
        ui: &Ui,
        pane: Rect,
        row_height: f32,
        tracks: &[Arc<Track>],
    ) -> (f64, Vec<Command>) {
        ui.input(|input| {
            let Some(point) = input.pointer.hover_pos() else {
                return (0.0, Vec::new());
            };
            if self.drag.is_some() || input.pointer.primary_down() {
                return (0.0, Vec::new());
            }
            let x = (point.x - pane.left()).max(0.0);
            let mut rows = 0.0;
            let mut gains = Vec::new();
            let mut last_gain = None;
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
                if !self.in_automation_mode()
                    && modifiers.matches_exact(egui::Modifiers::CTRL)
                    && let Some(Hit::Lane {
                        clip: Some((clip, _)),
                        ..
                    }) = self.view.hit_test(pane, row_height, tracks, point)
                    && let Some(audio) = clip.audio()
                {
                    let db = last_gain
                        .filter(|(id, _)| *id == clip.id())
                        .map_or_else(|| audio.gain_db(), |(_, db)| db);
                    last_gain = Some((
                        clip.id(),
                        gain_notches(clip.id(), db, *unit, delta.y, &mut gains),
                    ));
                    continue;
                }
                let row_height = f64::from(row_height);
                let vertical = delta.y.abs() >= delta.x.abs();
                if vertical && !modifiers.ctrl && !modifiers.shift {
                    rows -= f64::from(delta.y)
                        * match unit {
                            MouseWheelUnit::Point => 1.0 / row_height,
                            MouseWheelUnit::Line => 1.0,
                            MouseWheelUnit::Page => self.lane_count as f64,
                        };
                    continue;
                }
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
                    self.view.zoom(x, (-points / (4.0 * row_height)).exp2());
                } else {
                    self.view.scroll(-points);
                }
            }
            (rows, gains)
        })
    }

    fn click(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
    ) -> Result<Option<TimelineAction>, ValueError> {
        let hit = response
            .interact_pointer_pos()
            .and_then(|point| self.view.hit_test(response.rect, row_height, tracks, point));
        let action = match hit {
            Some(Hit::Ruler { bar }) if response.clicked_by(PointerButton::Primary) => {
                TimelineAction::run(seek(bar)?)
            }
            Some(Hit::Lane { index, beat, clip })
                if response.clicked_by(PointerButton::Primary) =>
            {
                self.bar = View::bar_of(beat);
                if self.in_automation_mode() {
                    self.follow_automation_cursor(Ticks::try_from(View::beat_of_bar(self.bar))?);
                    return Ok(Some(TimelineAction::Point {
                        track: tracks[index].id().to_owned(),
                        next: PointAction::Stay,
                    }));
                }
                let double = response.double_clicked_by(PointerButton::Primary);
                let clip = clip.map(|(clip, _)| clip);
                self.clip_anchor =
                    clip.filter(|clip| double || clip.audio().is_some())
                        .map(|clip| ClipAnchor {
                            id: clip.id().to_owned(),
                            start: clip.start(),
                        });
                let next = if !double {
                    PointAction::Stay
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
            }) if !self.in_automation_mode() && response.secondary_clicked() => {
                TimelineAction::run(Command::ClipRemove {
                    clip: vec![clip.id().to_owned()],
                })
            }
            _ => return Ok(None),
        };
        Ok(Some(action))
    }
}

fn first_copy_bar(clip: &Clip) -> u64 {
    let start = clip.end().beats();
    let span = clip.length().beats() * f64::from(clip.loops());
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

fn gain_notches(
    clip: &str,
    mut db: f64,
    unit: MouseWheelUnit,
    delta: f32,
    commands: &mut Vec<Command>,
) -> f64 {
    if !delta.is_finite() || delta == 0.0 {
        return db;
    }
    let step = f64::from(delta.signum());
    // Line events carry a notch count; point and page events have no such count.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the absolute rounded line count becomes a saturating unsigned count"
    )]
    let notches = if unit == MouseWheelUnit::Line {
        delta.abs().round().max(1.0) as u32
    } else {
        1
    };
    for _ in 0..notches {
        let next = (db + step).clamp(*CLIP_GAIN.start(), *CLIP_GAIN.end());
        if (db - next).abs() < f64::EPSILON {
            break;
        }
        db = next;
        commands.push(Command::AudioGain {
            clip: clip.to_owned(),
            db,
        });
    }
    db
}

fn offset_by_bars(ticks: Ticks, step: i8) -> Result<Ticks, ValueError> {
    Ticks::try_from(ticks.beats() + f64::from(step) * Ticks::BAR.beats())
}

fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
