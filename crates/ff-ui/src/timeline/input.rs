use std::sync::Arc;

use egui::{Event, MouseWheelUnit, PointerButton, Response};
use ff_core::{CLIP_LOOPS, Clip, Command, Ticks, Track, ValueError};

use super::{
    Timeline,
    view::{Hit, View},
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
    FollowBar(u64),
    ArmTrack(String),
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
                self.follow_bar(self.offset_bar(step));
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
        let clip = self.selection(index, track).clip;
        if matches!(shortcut, Shortcut::Enter) {
            return Ok(Some(if clip.is_some() {
                TimelineAction::FocusRoll
            } else {
                TimelineAction::run(Command::ClipAdd {
                    track: track.id().to_owned(),
                    start: Ticks::try_from(View::beat_of_bar(self.bar))?,
                    length: Ticks::BAR,
                })
            }));
        }
        let Some(clip) = clip else { return Ok(None) };
        let action = match shortcut {
            Shortcut::Remove => TimelineAction::run(Command::ClipRemove {
                clip: vec![clip.id().to_owned()],
            }),
            Shortcut::MoveClip(step) if step > 0 || clip.start() != Ticks::ZERO => {
                TimelineAction::Run(
                    Command::ClipMove {
                        clip: clip.id().to_owned(),
                        start: offset_by_bars(clip.start(), step)?,
                        track: None,
                    },
                    AfterCommand::FollowBar(self.offset_bar(step)),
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
                AfterCommand::FollowBar(first_copy_bar(clip)),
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

    pub(crate) fn follow_bar(&mut self, bar: u64) {
        self.bar = bar;
        self.clip_beat = None;
        self.view.show_bar(bar, self.width);
    }

    pub(crate) fn pointer(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
    ) -> Result<Option<TimelineAction>, ValueError> {
        if let Some(point) = response.hover_pos() {
            let x = point.x - response.rect.left();
            let mut scrolled = false;
            response.ctx.input(|input| {
                for event in &input.events {
                    if let Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } = event
                    {
                        // Zoom uses vertical motion; scrolling ignores jitter on the weaker axis.
                        let amount = if modifiers.ctrl || delta.y.abs() >= delta.x.abs() {
                            delta.y
                        } else {
                            delta.x
                        };
                        let points = f64::from(amount)
                            * f64::from(match unit {
                                MouseWheelUnit::Point => 1.0,
                                MouseWheelUnit::Line => row_height,
                                MouseWheelUnit::Page => self.width,
                            });
                        if modifiers.ctrl {
                            self.view
                                .zoom(x, (-points / (4.0 * f64::from(row_height))).exp2());
                        } else {
                            self.view.scroll(-points);
                        }
                        scrolled = true;
                    }
                }
            });
            if scrolled {
                response.ctx.request_repaint();
            }
        }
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
                self.clip_beat = None;
                let next = if !response.double_clicked_by(PointerButton::Primary) {
                    PointAction::Stay
                } else if clip.is_some() {
                    self.clip_beat = Some(beat);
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
