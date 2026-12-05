use egui::{Context, Event, Key, Modifiers};
use ff_core::{Command, Note, Pitch, Ticks, Track, ValueError};
use ff_engine::Request;

use super::{Editor, view::midi};
use crate::keys;

pub(crate) struct Edit {
    pub(crate) request: Request,
    pub(crate) length: Option<Ticks>,
}

pub(crate) type EditResult = Result<Option<Edit>, ValueError>;

impl From<Command> for Edit {
    fn from(command: Command) -> Self {
        Self {
            request: command.into(),
            length: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Change {
    Move(f64, i16),
    Resize(f64),
    Velocity(i16),
    Remove,
}

pub(super) enum KeyAction {
    Cursor(i16, i16),
    Move(i16, i16),
    Resize(i16),
    Velocity(i16),
    Remove,
    Enter,
    All,
    Clear,
    Grid(isize),
    Zoom(f64),
    Seek,
    Loop,
}

pub(super) fn pressed(ctx: &Context) -> Option<KeyAction> {
    keys::take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            return None;
        };
        let direction = match key {
            Key::ArrowLeft => Some((-1, 0)),
            Key::ArrowRight => Some((1, 0)),
            Key::ArrowUp => Some((0, 1)),
            Key::ArrowDown => Some((0, -1)),
            _ => None,
        };
        if modifiers.matches_exact(Modifiers::SHIFT) {
            return if *key == Key::L {
                Some(KeyAction::Loop)
            } else {
                direction.map(|(x, y)| KeyAction::Move(x, y))
            };
        }
        if modifiers.matches_exact(Modifiers::ALT) {
            return direction
                .filter(|(_, y)| *y == 0)
                .map(|(x, _)| KeyAction::Resize(x));
        }
        if modifiers.matches_exact(Modifiers::CTRL) {
            return match key {
                Key::A => Some(KeyAction::All),
                Key::Equals | Key::Plus => Some(KeyAction::Zoom(0.8)),
                Key::Minus => Some(KeyAction::Zoom(1.25)),
                _ => None,
            };
        }
        if !modifiers.matches_exact(Modifiers::NONE) {
            return None;
        }
        match key {
            Key::PageUp => Some(KeyAction::Cursor(0, 12)),
            Key::PageDown => Some(KeyAction::Cursor(0, -12)),
            Key::Enter => Some(KeyAction::Enter),
            Key::Comma => Some(KeyAction::Velocity(-10)),
            Key::Period => Some(KeyAction::Velocity(10)),
            Key::Delete | Key::Backspace => Some(KeyAction::Remove),
            Key::Escape => Some(KeyAction::Clear),
            Key::OpenBracket => Some(KeyAction::Grid(-1)),
            Key::CloseBracket => Some(KeyAction::Grid(1)),
            Key::P => Some(KeyAction::Seek),
            _ => direction.map(|(x, y)| KeyAction::Cursor(x, y)),
        }
    })
}

impl Editor {
    pub(super) fn keyboard(&mut self, action: KeyAction, track: &Track) -> EditResult {
        let notes = track.notes();
        let step = self.view.step();
        match action {
            KeyAction::Cursor(x, y) => {
                self.cursor.0 = (self.cursor.0 + f64::from(x) * step).max(0.0);
                self.cursor.1 = midi(i16::from(self.cursor.1) + y);
                self.reveal();
            }
            KeyAction::Enter => {
                let start = Ticks::try_from(self.cursor.0)?;
                if let Some(note) = notes.iter().rev().find(|note| {
                    note.pitch().midi() == self.cursor.1
                        && note.start() <= start
                        && start.beats() < note.start().beats() + note.length().beats()
                }) {
                    self.selected.clear();
                    self.selected.insert(note.id().into());
                } else {
                    return Ok(Some(self.add(track.id())?));
                }
            }
            KeyAction::All => self.selected = notes.iter().map(|note| note.id().into()).collect(),
            KeyAction::Clear => self.selected.clear(),
            KeyAction::Grid(delta) => self.view.change_grid(delta),
            KeyAction::Zoom(factor) => self.view.zoom(self.view.x_of(self.cursor.0), factor),
            KeyAction::Seek => {
                return Ok(Some(
                    Command::Seek {
                        beat: Ticks::try_from(self.cursor.0)?,
                    }
                    .into(),
                ));
            }
            KeyAction::Loop => {
                let mut selected = self.selection(notes);
                if let Some(first) = selected.next() {
                    let end = selected
                        .chain([first])
                        .map(|note| note.start().beats() + note.length().beats())
                        .fold(0.0, f64::max);
                    return Ok(Some(
                        Command::LoopSet {
                            start: first.start(),
                            end: Ticks::try_from(end)?,
                        }
                        .into(),
                    ));
                }
            }
            KeyAction::Move(x, y) => {
                return self.change(notes, Change::Move(f64::from(x) * step, y));
            }
            KeyAction::Resize(x) => return self.change(notes, Change::Resize(f64::from(x) * step)),
            KeyAction::Velocity(delta) => return self.change(notes, Change::Velocity(delta)),
            KeyAction::Remove => return self.change(notes, Change::Remove),
        }
        Ok(None)
    }

    fn add(&self, track: &str) -> Result<Edit, ValueError> {
        Ok(Command::NoteAdd {
            track: track.into(),
            pitch: pitch(self.cursor.1)?,
            start: Ticks::try_from(self.cursor.0)?,
            length: self.length,
            vel: 100,
        }
        .into())
    }

    fn selection<'a>(&self, notes: &'a [Note]) -> impl Iterator<Item = &'a Note> {
        notes
            .iter()
            .filter(|note| self.selected.contains(note.id()))
    }

    fn reveal(&mut self) {
        let start = self.view.x_of(self.cursor.0);
        let end = self.view.x_of(self.cursor.0 + self.view.step());
        let pan = (end - self.size.x).max(0.0).min(start);
        let rows = self
            .view
            .row_offset((self.size.y - self.view.row_height).max(0.0));
        let row = i16::from(self.view.top_pitch) - i16::from(self.cursor.1);
        self.view.scroll(
            f64::from(pan) * self.view.beats_per_px,
            -row.min(0) - (row - rows).max(0),
        );
    }

    fn change(&self, notes: &[Note], change: Change) -> EditResult {
        let mut commands = Vec::new();
        let mut new_length = None;
        for note in self.selection(notes) {
            let (mut start, mut key, mut length, mut vel) = (None, None, None, None);
            match change {
                Change::Move(beats, semitones) => {
                    let target = Ticks::try_from(note.start().beats() + beats)?;
                    let new_pitch = i16::from(note.pitch().midi()) + semitones;
                    if target < Ticks::ZERO || !(0..=127).contains(&new_pitch) {
                        return Ok(None);
                    }
                    if target != note.start() {
                        start = Some(target);
                    }
                    if semitones != 0 {
                        key = Some(pitch(midi(new_pitch))?);
                    }
                }
                Change::Resize(delta) => {
                    let target = Ticks::try_from(note.length().beats() + delta)?;
                    if target != note.length() {
                        new_length.get_or_insert(target);
                        length = Some(target);
                    }
                }
                Change::Velocity(delta) => {
                    let target = u8::try_from((i16::from(note.vel()) + delta).clamp(1, 127))
                        .expect("clamped to the velocity range");
                    if target != note.vel() {
                        vel = Some(target);
                    }
                }
                Change::Remove => {
                    commands.push(Command::NoteRemove {
                        note: vec![note.id().into()],
                    });
                    continue;
                }
            }
            if start.is_some() || key.is_some() || length.is_some() || vel.is_some() {
                commands.push(Command::NoteSet {
                    note: note.id().into(),
                    start,
                    pitch: key,
                    length,
                    vel,
                });
            }
        }
        Ok(request(commands).map(|request| Edit {
            request,
            length: new_length,
        }))
    }
}

fn pitch(midi: u8) -> Result<Pitch, ValueError> {
    midi.to_string().parse()
}

fn request(mut commands: Vec<Command>) -> Option<Request> {
    if commands.len() > 1 {
        Some(Request::Batch(
            commands
                .into_iter()
                .enumerate()
                .map(|(i, command)| (i + 1, command))
                .collect(),
        ))
    } else {
        commands.pop().map(Request::Command)
    }
}
