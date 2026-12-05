use std::sync::Arc;

use egui::{Context, Event, Key, Modifiers, MouseWheelUnit, Response};
use ff_core::{CLIP_LOOPS, Command, Ticks, Track, ValueError};

use super::{
    Timeline,
    view::{Hit, View},
};
use crate::keys;

#[derive(Clone, Copy)]
pub(crate) enum Shortcut {
    Move(i8),
    Zoom(f64),
    Seek,
    Enter,
    Remove,
    MoveClip(i8),
    MoveClipTrack(i8),
    Copy,
    Resize(i8),
    Repeat(i8),
    SongLoop,
}

pub(crate) enum KeyAction {
    Run(Command, AfterCommand),
    FocusRoll,
}

pub(crate) enum AfterCommand {
    Stay,
    FollowBar(u64),
    ArmTrack(String),
}

impl KeyAction {
    fn run(command: Command) -> Self {
        Self::Run(command, AfterCommand::Stay)
    }
}

pub(crate) fn pressed(ctx: &Context) -> Option<Shortcut> {
    keys::take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        if modifiers.matches_exact(Modifiers::NONE) {
            match key {
                Key::ArrowLeft => Some(Shortcut::Move(-1)),
                Key::ArrowRight => Some(Shortcut::Move(1)),
                Key::P => Some(Shortcut::Seek),
                Key::Enter if !repeat => Some(Shortcut::Enter),
                Key::Delete | Key::Backspace => Some(Shortcut::Remove),
                Key::D if !repeat => Some(Shortcut::Copy),
                Key::Comma if !repeat => Some(Shortcut::Repeat(-1)),
                Key::Period if !repeat => Some(Shortcut::Repeat(1)),
                _ => None,
            }
        } else if !repeat && modifiers.matches_exact(Modifiers::SHIFT) {
            match key {
                Key::ArrowLeft => Some(Shortcut::MoveClip(-1)),
                Key::ArrowRight => Some(Shortcut::MoveClip(1)),
                Key::ArrowUp => Some(Shortcut::MoveClipTrack(-1)),
                Key::ArrowDown => Some(Shortcut::MoveClipTrack(1)),
                Key::L => Some(Shortcut::SongLoop),
                _ => None,
            }
        } else if !repeat && modifiers.matches_exact(Modifiers::ALT) {
            match key {
                Key::ArrowLeft => Some(Shortcut::Resize(-1)),
                Key::ArrowRight => Some(Shortcut::Resize(1)),
                _ => None,
            }
        } else if modifiers.matches_exact(Modifiers::CTRL) {
            match key {
                Key::Equals | Key::Plus => Some(Shortcut::Zoom(2.0)),
                Key::Minus => Some(Shortcut::Zoom(0.5)),
                _ => None,
            }
        } else {
            None
        }
    })
}

impl Timeline {
    pub(crate) fn key(
        &mut self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        armed: Option<&str>,
    ) -> Result<Option<KeyAction>, ValueError> {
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
            Shortcut::Seek => seek(self.bar).map(|command| Some(KeyAction::run(command))),
            edit => self.edit_key(edit, tracks, armed),
        }
    }

    fn edit_key(
        &self,
        shortcut: Shortcut,
        tracks: &[Arc<Track>],
        armed: Option<&str>,
    ) -> Result<Option<KeyAction>, ValueError> {
        let Some(index) = tracks.iter().position(|track| Some(track.id()) == armed) else {
            return Ok(None);
        };
        let track = &tracks[index];
        let clip = self.selection(index, track).clip;
        if matches!(shortcut, Shortcut::Enter) {
            return Ok(Some(if clip.is_some() {
                KeyAction::FocusRoll
            } else {
                KeyAction::run(Command::ClipAdd {
                    track: track.id().to_owned(),
                    start: Ticks::try_from(View::beat_of_bar(self.bar))?,
                    length: Ticks::BAR,
                })
            }));
        }
        let Some(clip) = clip else { return Ok(None) };
        let action = match shortcut {
            Shortcut::Remove => KeyAction::run(Command::ClipRemove {
                clip: vec![clip.id().to_owned()],
            }),
            Shortcut::MoveClip(step) if step > 0 || clip.start() != Ticks::ZERO => KeyAction::Run(
                Command::ClipMove {
                    clip: clip.id().to_owned(),
                    start: offset(clip.start(), step)?,
                    track: None,
                },
                AfterCommand::FollowBar(self.offset_bar(step)),
            ),
            Shortcut::MoveClipTrack(step) => {
                let neighbor = index
                    .checked_add_signed(isize::from(step))
                    .and_then(|next| tracks.get(next));
                let Some(neighbor) = neighbor else {
                    return Ok(None);
                };
                let track = neighbor.id().to_owned();
                KeyAction::Run(
                    Command::ClipMove {
                        clip: clip.id().to_owned(),
                        start: clip.start(),
                        track: Some(track.clone()),
                    },
                    AfterCommand::ArmTrack(track),
                )
            }
            Shortcut::Copy => {
                let start = clip.end();
                let bar = View::bar_of(start.beats());
                let next = bar.saturating_add(1);
                // Use the first bar start inside the copy, even if it starts off the grid.
                let bar = if View::beat_of_bar(bar) < start.beats()
                    && View::beat_of_bar(next)
                        < start.beats() + (start.beats() - clip.start().beats())
                {
                    next
                } else {
                    bar
                };
                KeyAction::Run(
                    Command::ClipCopy {
                        clip: clip.id().to_owned(),
                        start,
                        track: None,
                    },
                    AfterCommand::FollowBar(bar),
                )
            }
            Shortcut::Resize(step) if step > 0 || clip.length() > Ticks::BAR => {
                KeyAction::run(Command::ClipLength {
                    clip: clip.id().to_owned(),
                    length: offset(clip.length(), step)?,
                })
            }
            Shortcut::Repeat(step) => {
                let count = clip.loops().saturating_add_signed(i32::from(step));
                if !CLIP_LOOPS.contains(&count) {
                    return Ok(None);
                }
                KeyAction::run(Command::ClipLoop {
                    clip: clip.id().to_owned(),
                    count,
                })
            }
            Shortcut::SongLoop => KeyAction::run(Command::LoopSet {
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
        self.view.show_bar(bar, self.width);
    }

    pub(crate) fn pointer(
        &mut self,
        response: &Response,
        row_height: f32,
        tracks: &[Arc<Track>],
    ) -> Result<Option<Command>, ValueError> {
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
        if response.clicked()
            && let Some(point) = response.interact_pointer_pos()
        {
            match self.view.hit_test(response.rect, row_height, tracks, point) {
                Some(Hit::Ruler { bar }) => return seek(bar).map(Some),
                Some(Hit::Lane { index, beat, .. }) => {
                    self.bar = View::bar_of(beat);
                    return Ok(Some(Command::TrackArm {
                        track: tracks[index].id().to_owned(),
                    }));
                }
                None => {}
            }
        }
        Ok(None)
    }
}

fn offset(ticks: Ticks, step: i8) -> Result<Ticks, ValueError> {
    Ticks::try_from(ticks.beats() + f64::from(step) * Ticks::BAR.beats())
}

fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
