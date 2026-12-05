use egui::{Context, Event, Key, Modifiers};
use ff_core::{Command, Ticks, ValueError};

use super::{Timeline, view::View};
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
}

fn seek(bar: u64) -> Result<Command, ValueError> {
    Ok(Command::Seek {
        beat: Ticks::try_from(View::beat_of_bar(bar))?,
    })
}
