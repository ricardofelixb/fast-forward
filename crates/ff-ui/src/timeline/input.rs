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
}

pub(crate) fn pressed(ctx: &Context) -> Option<Shortcut> {
    keys::take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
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
    pub(crate) fn key(&mut self, shortcut: Shortcut) -> Result<Option<Command>, ValueError> {
        match shortcut {
            Shortcut::Move(step) => {
                self.bar = self.bar.saturating_add_signed(i64::from(step)).max(1);
                self.view.show_bar(self.bar, self.width);
            }
            Shortcut::Zoom(factor) => {
                let x = self.view.x_of(View::beat_of_bar(self.bar));
                self.view.zoom(x, factor);
            }
            Shortcut::Seek => return seek(self.bar).map(Some),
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
