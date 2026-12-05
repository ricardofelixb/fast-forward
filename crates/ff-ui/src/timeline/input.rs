use std::sync::Arc;

use egui::{Context, Event, Key, Modifiers, MouseWheelUnit, Response};
use ff_core::{Command, Ticks, Track, ValueError};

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
}

pub(crate) enum KeyAction {
    Run(Command),
    FocusRoll,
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
                Key::Delete | Key::Backspace if !repeat => Some(Shortcut::Remove),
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
        track: Option<&Track>,
    ) -> Result<Option<KeyAction>, ValueError> {
        match shortcut {
            Shortcut::Move(step) => {
                self.bar = self.bar.saturating_add_signed(i64::from(step)).max(1);
                self.view.show_bar(self.bar, self.width);
            }
            Shortcut::Zoom(factor) => {
                let x = self.view.x_of(View::beat_of_bar(self.bar));
                self.view.zoom(x, factor);
            }
            Shortcut::Seek => return seek(self.bar).map(|command| Some(KeyAction::Run(command))),
            Shortcut::Enter => {
                if let Some(track) = track {
                    let action = if self.selection(0, track).clip.is_some() {
                        KeyAction::FocusRoll
                    } else {
                        KeyAction::Run(Command::ClipAdd {
                            track: track.id().to_owned(),
                            start: Ticks::try_from(View::beat_of_bar(self.bar))?,
                            length: Ticks::BAR,
                        })
                    };
                    return Ok(Some(action));
                }
            }
            Shortcut::Remove => {
                if let Some(clip) = track.and_then(|track| self.selection(0, track).clip) {
                    return Ok(Some(KeyAction::Run(Command::ClipRemove {
                        clip: vec![clip.id().to_owned()],
                    })));
                }
            }
        }
        Ok(None)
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

fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
