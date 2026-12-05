use std::sync::Arc;

use egui::{CursorIcon, Event, MouseWheelUnit, PointerButton, Rect, Response, Ui};
use ff_core::{CLIP_LOOPS, Clip, Command, Ticks, Track, ValueError};

use super::{
    ClipAnchor, Timeline,
    view::{ClipPart, Hit, View, clip_at},
};
use crate::keys::TimelineShortcut as Shortcut;

pub(crate) enum TimelineAction {
    Run(Command, AfterCommand),
    FocusRoll,
    Point { track: String, next: PointAction },
}

pub(crate) enum PointAction {
    Stay,
    Add(Ticks),
    FocusRoll,
}

pub(crate) enum AfterCommand {
    Stay,
    FocusRoll,
    FollowBar {
        bar: u64,
        anchor: Option<ClipAnchor>,
    },
    ArmTrack(String),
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
    ) -> Option<Preview> {
        let (source, clip) = self.source(tracks)?;
        let step = if alt { 1.0 } else { Ticks::BAR.beats() };
        let snap = |beats: f64| (beats / step).round() * step;
        let delta = beat - self.grab;
        let mut start = clip.start();
        let mut length = clip.length();
        let lane = match self.part {
            ClipPart::Body => {
                if delta.abs() >= f64::EPSILON {
                    start = Ticks::try_from(snap(start.beats() + delta)).ok()?;
                }
                target?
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
            allowed: start >= Ticks::ZERO && !overlaps,
        })
    }

    fn finish(self, tracks: &[Arc<Track>], preview: Preview) -> Option<TimelineAction> {
        let track = tracks[preview.lane].id();
        if !preview.allowed {
            return None;
        }
        let (_, clip) = self.source(tracks)?;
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
            },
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
    fn run(command: Command) -> Self {
        Self::Run(command, AfterCommand::Stay)
    }
}

impl Timeline {
    pub(crate) fn key(
        &mut self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        armed: Option<&str>,
    ) -> Result<Option<TimelineAction>, ValueError> {
        match shortcut {
            Shortcut::Move(step) => {
                self.follow_bar(self.offset_bar(step), None);
                Ok(None)
            }
            Shortcut::Zoom(factor) => {
                let x = self.view.x_of(View::beat_of_bar(self.bar));
                self.view.zoom(x, factor);
                Ok(None)
            }
            Shortcut::Seek => seek(self.bar).map(|command| Some(TimelineAction::run(command))),
            edit => self.edit_key(edit, tracks, armed),
        }
    }

    fn edit_key(
        &self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        armed: Option<&str>,
    ) -> Result<Option<TimelineAction>, ValueError> {
        let Some(index) = tracks.iter().position(|track| Some(track.id()) == armed) else {
            return Ok(None);
        };
        let track = &tracks[index];
        let clip = self.chosen_clip(track);
        if matches!(shortcut, Shortcut::Enter) {
            return Ok(Some(if clip.is_some() {
                TimelineAction::FocusRoll
            } else {
                TimelineAction::Run(
                    Command::ClipAdd {
                        track: track.id().to_owned(),
                        start: Ticks::try_from(View::beat_of_bar(self.bar))?,
                        length: Ticks::BAR,
                    },
                    AfterCommand::FocusRoll,
                )
            }));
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
                    },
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
                    },
                    AfterCommand::ArmTrack(track),
                )
            }
            Shortcut::Copy => TimelineAction::Run(
                Command::ClipCopy {
                    clip: clip.id().to_owned(),
                    start: clip.end(),
                    track: None,
                },
                AfterCommand::FollowBar {
                    bar: first_copy_bar(clip),
                    anchor: None,
                },
            ),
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
    ) -> Result<Option<TimelineAction>, ValueError> {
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
            return Ok(self.drag_pointer(response, row_height, tracks));
        }
        if let Some(point) = response.hover_pos()
            && let Some(Hit::Lane {
                clip: Some((_, ClipPart::RightEdge)),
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
    ) -> Option<TimelineAction> {
        let drag = self.drag.as_ref()?;
        let (alt, down) = response
            .ctx
            .input(|input| (input.modifiers.alt, input.pointer.primary_down()));
        if drag.part == ClipPart::RightEdge {
            response.ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        self.preview = response.interact_pointer_pos().and_then(|point| {
            let target = match self.view.hit_test(response.rect, row_height, tracks, point) {
                Some(Hit::Lane { index, .. }) => Some(index),
                _ => None,
            };
            let beat = self.view.beat_at(point.x - response.rect.left());
            drag.preview(tracks, target, beat, alt)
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
    pub(crate) fn wheel(&mut self, ui: &Ui, pane: Rect, row_height: f32) -> f64 {
        ui.input(|input| {
            let Some(point) = input.pointer.hover_pos() else {
                return 0.0;
            };
            if self.drag.is_some() || input.pointer.primary_down() {
                return 0.0;
            }
            let x = (point.x - pane.left()).max(0.0);
            let row_height = f64::from(row_height);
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
            rows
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
                self.clip_anchor = None;
                let next = if !response.double_clicked_by(PointerButton::Primary) {
                    PointAction::Stay
                } else if let Some((clip, _)) = clip {
                    self.clip_anchor = Some(ClipAnchor {
                        id: clip.id().to_owned(),
                        start: clip.start(),
                    });
                    PointAction::FocusRoll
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

fn offset_by_bars(ticks: Ticks, step: i8) -> Result<Ticks, ValueError> {
    Ticks::try_from(ticks.beats() + f64::from(step) * Ticks::BAR.beats())
}

fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
