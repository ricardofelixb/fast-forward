use std::collections::{BTreeMap, BTreeSet};

use egui::{Context, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Response};
use ff_core::{Clip, Command, Note, Pitch, Project, Round, Ticks, ValueError};
use ff_engine::Request;

use super::{
    Editor, Target,
    view::{View, midi},
};
use crate::keys;

pub(super) const NOTHING_TO_PASTE: &str = "Nothing to paste.";

pub(crate) enum Edit {
    Request {
        request: Request,
        length: Option<Ticks>,
        message: Option<String>,
    },
    Message(String),
}

pub(crate) type EditResult = Result<Option<Edit>, ValueError>;

impl From<Command> for Edit {
    fn from(command: Command) -> Self {
        Self::Request {
            request: command.into(),
            length: None,
            message: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Change {
    Move(f64, i16),
    Resize(f64),
    Velocity(i16),
    Remove,
}

#[derive(Clone, Copy)]
pub(crate) enum KeyAction {
    Cursor(i16, i16),
    Move(i16, i16),
    Resize(i16),
    Velocity(i16),
    Remove,
    Enter,
    All,
    Copy,
    Paste,
    Quantize,
    SnapToScale,
    Swing(i8),
    Grid(isize),
    Zoom(f64),
    Seek,
    Loop,
    ToggleVelocityLane,
}

pub(crate) fn pressed(ctx: &Context) -> Option<KeyAction> {
    keys::take_shortcut(ctx, |event| {
        match event {
            Event::Copy => return Some(KeyAction::Copy),
            Event::Paste(_) => return Some(KeyAction::Paste),
            _ if keys::paste_key(event) => return Some(KeyAction::Paste),
            _ => {}
        }
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            repeat,
            ..
        } = event
        else {
            return None;
        };
        let clipboard = modifiers.command_only() || modifiers.matches_exact(Modifiers::CTRL);
        match key {
            Key::Copy => return Some(KeyAction::Copy),
            Key::C if clipboard => return Some(KeyAction::Copy),
            _ => {}
        }
        let direction = match key {
            Key::ArrowLeft => Some((-1, 0)),
            Key::ArrowRight => Some((1, 0)),
            Key::ArrowUp => Some((0, 1)),
            Key::ArrowDown => Some((0, -1)),
            _ => None,
        };
        if modifiers.matches_exact(Modifiers::SHIFT) {
            return match key {
                Key::L => Some(KeyAction::Loop),
                Key::G => Some(KeyAction::Swing(-10)),
                _ => direction.map(|(x, y)| KeyAction::Move(x, y)),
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
                Key::U => Some(KeyAction::Quantize),
                Key::K => Some(KeyAction::SnapToScale),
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
            Key::Enter if !repeat => Some(KeyAction::Enter),
            Key::Comma => Some(KeyAction::Velocity(-10)),
            Key::Period => Some(KeyAction::Velocity(10)),
            Key::V if !repeat => Some(KeyAction::ToggleVelocityLane),
            Key::Delete | Key::Backspace => Some(KeyAction::Remove),
            Key::OpenBracket => Some(KeyAction::Grid(-1)),
            Key::CloseBracket => Some(KeyAction::Grid(1)),
            Key::P => Some(KeyAction::Seek),
            Key::G => Some(KeyAction::Swing(10)),
            _ => direction.map(|(x, y)| KeyAction::Cursor(x, y)),
        }
    })
}

pub(super) fn lane_press(response: &Response) -> Option<(Pos2, bool)> {
    if !response.is_pointer_button_down_on() && !response.clicked_by(PointerButton::Primary) {
        return None;
    }
    response.ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            } => Some((*pos, modifiers.shift)),
            _ => None,
        })
    })
}

#[derive(Clone, Copy)]
pub(super) struct StemHit {
    distance: f32,
    selected: bool,
}

impl StemHit {
    pub(super) fn new(pointer_x: f32, start_x: f32, selected: bool) -> Option<Self> {
        let distance = (pointer_x - start_x).abs();
        (distance <= 4.0).then_some(Self { distance, selected })
    }

    pub(super) fn wins(self, best: Self) -> bool {
        self.distance
            .total_cmp(&best.distance)
            .then(best.selected.cmp(&self.selected))
            .is_le()
    }
}

const SELECT_FIRST: &str = "Select notes first (Ctrl+A selects the clip).";

fn note_count(verb: &str, count: usize) -> String {
    let noun = if count == 1 { "note" } else { "notes" };
    format!("{verb} {count} {noun}.")
}

impl Editor {
    pub(super) fn keyboard(
        &mut self,
        action: KeyAction,
        target: Target<'_>,
        copied: &mut BTreeSet<String>,
        project: &Project,
    ) -> EditResult {
        if self.drag.is_some() {
            return Ok(None);
        }
        let step = self.view.step();
        let notes = target.notes();
        match action {
            KeyAction::Cursor(x, y) => {
                let last_cell = self.view.cell_start(self.last_start(), true);
                let next = self.cursor.0 + f64::from(x) * step;
                self.cursor.0 = self.bound_cursor(next.min(last_cell.max(self.cursor.0)));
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
                    return Ok(Some(self.add(target)?));
                }
            }
            KeyAction::All => self.selected = notes.iter().map(|note| note.id().into()).collect(),
            KeyAction::Copy => {
                if self.selected.is_empty() {
                    return Ok(Some(Edit::Message(SELECT_FIRST.into())));
                }
                copied.clone_from(&self.selected);
                return Ok(Some(Edit::Message(note_count("Copied", copied.len()))));
            }
            KeyAction::Paste => return self.paste(copied, project),
            KeyAction::Quantize => return self.timing(notes, None, SELECT_FIRST),
            KeyAction::SnapToScale => {
                let ids: Vec<_> = self.selection(notes).map(|note| note.id().into()).collect();
                return Ok(Some(Edit::Request {
                    request: Command::ScaleFix {
                        track: target.track.id().into(),
                        note: (!ids.is_empty()).then_some(ids),
                        round: Round::Down,
                    }
                    .into(),
                    length: None,
                    message: Some("Snapped notes to the song scale.".into()),
                }));
            }
            KeyAction::Swing(delta) => return self.timing(notes, Some(delta), SELECT_FIRST),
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
                return self.change(notes, Change::Move(f64::from(x) * step, y), None);
            }
            KeyAction::Resize(x) => {
                return self.change(notes, Change::Resize(f64::from(x) * step), None);
            }
            KeyAction::Velocity(delta) => return self.change(notes, Change::Velocity(delta), None),
            KeyAction::Remove => return self.change(notes, Change::Remove, None),
            KeyAction::ToggleVelocityLane => {} // Handled by Roll, not the track editor.
        }
        Ok(None)
    }

    fn paste(&self, copied: &mut BTreeSet<String>, project: &Project) -> EditResult {
        let Some(clip) = &self.clip else {
            return Ok(None);
        };
        if !copied.is_empty() {
            *copied = project
                .tracks()
                .iter()
                .flat_map(|track| track.clips())
                .flat_map(Clip::notes)
                .map(Note::id)
                .filter(|id| copied.contains(*id))
                .map(str::to_owned)
                .collect();
        }
        if copied.is_empty() {
            return Ok(Some(Edit::Message(NOTHING_TO_PASTE.into())));
        }
        let command = Command::NoteCopy {
            note: copied.iter().cloned().collect(),
            to: Ticks::try_from(self.cursor.0)?,
            clip: Some(clip.clone()),
        };
        Ok(Some(Edit::Request {
            request: command.into(),
            length: None,
            message: Some(note_count("Pasted", copied.len())),
        }))
    }

    pub(super) fn timing(
        &mut self,
        notes: &[Note],
        swing_delta: Option<i8>,
        empty_message: &str,
    ) -> EditResult {
        let note: Vec<_> = self.selection(notes).map(|note| note.id().into()).collect();
        if note.is_empty() {
            return Ok(Some(Edit::Message(empty_message.into())));
        }
        let grid = Ticks::try_from(self.view.step())?;
        let grid_name = match self.view.divisions() {
            1 => "1 beat".into(),
            divisions => format!("1/{divisions} beat"),
        };
        let (command, message) = if let Some(delta) = swing_delta {
            self.swing = self.swing.saturating_add_signed(delta).min(100);
            (
                Command::NoteSwing {
                    note,
                    grid,
                    amount: f64::from(self.swing),
                },
                format!("Swing {}% on {grid_name}.", self.swing),
            )
        } else {
            let count = note.len();
            let noun = if count == 1 { "note" } else { "notes" };
            (
                Command::NoteQuantize {
                    note,
                    grid,
                    amount: 100.0,
                },
                format!("Quantized {count} {noun} to {grid_name}."),
            )
        };
        Ok(Some(Edit::Request {
            request: command.into(),
            length: None,
            message: Some(message),
        }))
    }

    fn add(&self, target: Target<'_>) -> Result<Edit, ValueError> {
        let pitch = pitch(self.cursor.1)?;
        let message = target.kit.and_then(|kit| {
            (!kit.pads().iter().any(|pad| pad.note == pitch)).then(|| {
                format!(
                    "No pad at {}. Note added; map this key in the kit inspector to hear it.",
                    super::pitch_name(pitch.midi())
                )
            })
        });
        Ok(Edit::Request {
            request: Command::NoteAdd {
                track: target.track.id().into(),
                pitch,
                start: Ticks::try_from(self.cursor.0)?,
                length: self.length,
                vel: 100,
            }
            .into(),
            length: None,
            message,
        })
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

    fn change(&self, notes: &[Note], change: Change, drag: Option<&DragKind>) -> EditResult {
        let mut commands = Vec::new();
        let mut new_length = None;
        for note in self.selection(notes) {
            let (mut start, mut key, mut length, mut vel) = (None, None, None, None);
            match change {
                Change::Move(beats, semitones) => {
                    let target = Ticks::try_from(note.start().beats() + beats)?;
                    let new_pitch = i16::from(note.pitch().midi()) + semitones;
                    if target.beats() < self.range.start || !(0..=127).contains(&new_pitch) {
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
                        if new_length.is_none()
                            || matches!(drag, Some(DragKind::Resize(id)) if id == note.id())
                        {
                            new_length = Some(target);
                        }
                        length = Some(target);
                    }
                }
                Change::Velocity(delta) => {
                    let original = if let Some(DragKind::Velocity(drag)) = drag {
                        let Some(&original) = drag.original.get(note.id()) else {
                            continue;
                        };
                        original
                    } else {
                        note.vel()
                    };
                    let target = shifted_velocity(original, delta);
                    if target != original && target != note.vel() {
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
        Ok(request(commands).map(|request| Edit::Request {
            request,
            length: new_length,
            message: None,
        }))
    }
}

#[derive(Debug)]
pub(super) struct Drag {
    from: Pos2,
    to: Pos2,
    snap: bool,
    kind: DragKind,
}

#[derive(Debug)]
enum DragKind {
    Move,
    Resize(String),
    Velocity(VelocityDrag),
    Box,
    Loop,
}

#[derive(Debug)]
pub(super) struct VelocityDrag {
    pub(super) pressed: String,
    original: BTreeMap<String, u8>,
}

impl VelocityDrag {
    pub(super) fn velocity(&self, id: &str, delta: i16) -> Option<u8> {
        self.original
            .get(id)
            .map(|&original| shifted_velocity(original, delta))
    }
}

fn shifted_velocity(original: u8, delta: i16) -> u8 {
    midi(i16::from(original) + delta).max(1)
}

#[derive(Clone, Copy)]
pub(super) enum Preview {
    Notes(Change),
    Box(Rect),
    Loop(f64, f64),
}

impl Drag {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "vertical motion is rounded and bounded to the MIDI velocity span"
    )]
    fn velocity_delta(&self) -> i16 {
        (self.from.y - self.to.y).round().clamp(-126.0, 126.0) as i16
    }

    fn preview(&self, view: View) -> Preview {
        let beats = || {
            view.snap(
                f64::from(self.to.x - self.from.x) * view.beats_per_px,
                self.snap,
            )
        };
        match self.kind {
            DragKind::Move => Preview::Notes(Change::Move(
                beats(),
                i16::from(view.pitch_at(self.to.y)) - i16::from(view.pitch_at(self.from.y)),
            )),
            DragKind::Resize(_) => Preview::Notes(Change::Resize(beats())),
            DragKind::Velocity(_) => Preview::Notes(Change::Velocity(self.velocity_delta())),
            DragKind::Box => Preview::Box(Rect::from_two_pos(self.from, self.to)),
            DragKind::Loop => {
                let at = |x| view.snap(view.beat_at(x).max(0.0), self.snap);
                Preview::Loop(
                    at(self.from.x.min(self.to.x)),
                    at(self.from.x.max(self.to.x)),
                )
            }
        }
    }
}

impl Change {
    pub(super) fn rect(self, view: View, note: &Note, min_start: f64) -> Option<Rect> {
        let (start, length, pitch) = (
            note.start().beats(),
            note.length().beats(),
            note.pitch().midi(),
        );
        match self {
            Self::Move(beats, semitones) => {
                let pitch = i16::from(pitch) + semitones;
                let start = Ticks::try_from(start + beats).ok()?;
                (start.beats() >= min_start && (0..=127).contains(&pitch))
                    .then(|| view.rect(start.beats(), length, midi(pitch)))
            }
            Self::Resize(beats) => {
                let length = Ticks::try_from(length + beats).ok()?;
                (length >= Ticks::ONE).then(|| view.rect(start, length.beats(), pitch))
            }
            _ => None,
        }
    }
}

impl Editor {
    pub(super) fn velocity_drag(&self) -> Option<&VelocityDrag> {
        match &self.drag.as_ref()?.kind {
            DragKind::Velocity(drag) => Some(drag),
            _ => None,
        }
    }

    pub(super) fn preview(&self, notes: &[Note]) -> Option<Preview> {
        let preview = self.drag.as_ref()?.preview(self.view);
        if let Preview::Notes(change @ (Change::Move(..) | Change::Resize(_))) = preview
            && !self
                .selection(notes)
                .all(|note| change.rect(self.view, note, self.range.start).is_some())
        {
            return None;
        }
        Some(preview)
    }

    pub(super) fn pointer(
        &mut self,
        response: &Response,
        lane_hover: Option<Pos2>,
        grid: Rect,
        target: Target<'_>,
    ) -> EditResult {
        let notes = target.notes();
        if self.velocity_drag().is_some() {
            return self.velocity_pointer(&response.ctx, notes);
        }
        let local = |pos: Pos2| pos - grid.min.to_vec2();
        let (origin, modifiers, down) = response.ctx.input(|input| {
            (
                input.pointer.press_origin(),
                input.modifiers,
                input.pointer.primary_down(),
            )
        });
        let snap = !modifiers.alt;
        if response.drag_started_by(PointerButton::Primary)
            && let Some(from) = origin.map(local).filter(|pos| pos.x >= 0.0)
        {
            let kind = if from.y < 0.0 {
                DragKind::Loop
            } else if let Some(hit) = self.view.hit(from, notes) {
                let note = &notes[hit.index];
                if !self.selected.contains(note.id()) {
                    self.select(note, modifiers.shift);
                }
                if hit.edge {
                    DragKind::Resize(note.id().into())
                } else {
                    DragKind::Move
                }
            } else {
                DragKind::Box
            };
            self.drag = Some(Drag {
                from,
                to: from,
                snap,
                kind,
            });
        }
        let pos = response.interact_pointer_pos().map(local);
        if let Some(drag) = &mut self.drag {
            if let Some(pos) = pos {
                drag.to = pos;
            }
            drag.snap = snap;
            if response.drag_stopped_by(PointerButton::Primary) {
                if let Some(drag) = self.drag.take() {
                    return self.finish(notes, &drag, modifiers.shift);
                }
            } else if !down {
                self.drag = None;
            }
            return Ok(None);
        }
        if let Some(hover) = response.hover_pos().or(lane_hover) {
            response
                .ctx
                .input(|input| self.scroll(&input.events, local(hover)));
        }
        let Some(pos) = pos.filter(|pos| pos.x >= 0.0) else {
            return Ok(None);
        };
        if response.clicked_by(PointerButton::Primary) {
            let beat = self.view.beat_at(pos.x).max(0.0);
            if pos.y < 0.0 {
                return Ok(Some(
                    Command::Seek {
                        beat: Ticks::try_from(self.view.snap(beat, snap))?,
                    }
                    .into(),
                ));
            }
            self.cursor = (
                self.bound_cursor(self.view.cell_start(beat, snap)),
                self.view.pitch_at(pos.y),
            );
            if let Some(hit) = self.view.hit(pos, notes) {
                self.select(&notes[hit.index], modifiers.shift);
            } else {
                self.selected.clear();
                if self.range.contains(&beat) && response.double_clicked_by(PointerButton::Primary)
                {
                    return Ok(Some(self.add(target)?));
                }
            }
        } else if response.secondary_clicked()
            && pos.y >= 0.0
            && let Some(hit) = self.view.hit(pos, notes)
        {
            return Ok(Some(
                Command::NoteRemove {
                    note: vec![notes[hit.index].id().into()],
                }
                .into(),
            ));
        }
        Ok(None)
    }

    fn velocity_pointer(&mut self, ctx: &Context, notes: &[Note]) -> EditResult {
        // The normal drag threshold would ignore a one-pixel velocity change.
        let (pos, released, down) = ctx.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.interact_pos(),
                pointer.primary_released(),
                pointer.primary_down(),
            )
        });
        if let (Some(pos), Some(drag)) = (pos, &mut self.drag) {
            drag.to = pos;
        }
        if released && let Some(drag) = self.drag.take() {
            return self.finish(notes, &drag, false);
        }
        if !down {
            self.drag = None;
        }
        Ok(None)
    }

    pub(super) fn press_stem(&mut self, at: Pos2, extend: bool, grid: Rect, notes: &[Note]) {
        let mut best: Option<(&Note, StemHit)> = None;
        for note in notes {
            let start = grid.left() + self.view.x_of(note.start().beats());
            if grid.x_range().contains(start)
                && let Some(hit) = StemHit::new(at.x, start, self.selected.contains(note.id()))
                && best.is_none_or(|(_, previous)| hit.wins(previous))
            {
                best = Some((note, hit));
            }
        }
        let Some((note, hit)) = best else { return };
        if !hit.selected {
            self.select(note, extend);
        }
        self.drag = Some(Drag {
            from: at,
            to: at,
            snap: false,
            kind: DragKind::Velocity(VelocityDrag {
                pressed: note.id().into(),
                original: self
                    .selection(notes)
                    .map(|note| (note.id().into(), note.vel()))
                    .collect(),
            }),
        });
    }

    fn select(&mut self, note: &Note, extend: bool) {
        if !extend {
            self.selected.clear();
        }
        self.selected.insert(note.id().into());
    }

    fn finish(&mut self, notes: &[Note], drag: &Drag, extend: bool) -> EditResult {
        match drag.preview(self.view) {
            Preview::Notes(change) => self.change(notes, change, Some(&drag.kind)),
            Preview::Box(rect) => {
                if !extend {
                    self.selected.clear();
                }
                self.selected.extend(
                    notes
                        .iter()
                        .filter(|note| rect.intersect(self.view.note_rect(note)).is_positive())
                        .map(|note| note.id().to_owned()),
                );
                Ok(None)
            }
            Preview::Loop(start, end) => {
                let (start, end) = (Ticks::try_from(start)?, Ticks::try_from(end)?);
                Ok((start < end).then(|| Edit::Request {
                    request: Request::Batch(vec![
                        (1, Command::LoopSet { start, end }),
                        (2, Command::LoopOn),
                    ]),
                    length: None,
                    message: None,
                }))
            }
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "whole rows are taken from accumulated scroll motion"
    )]
    fn scroll(&mut self, events: &[Event], pointer: Pos2) {
        for event in events {
            let Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            let amount = if delta.y == 0.0 { delta.x } else { delta.y };
            let base_height = self.view.row_height / self.row_scale;
            let height = if modifiers.ctrl || modifiers.shift {
                base_height
            } else {
                self.view.row_height
            };
            let rows = amount
                * match unit {
                    MouseWheelUnit::Point => 1.0 / height,
                    MouseWheelUnit::Line => 1.0,
                    MouseWheelUnit::Page => self.size.y / height,
                };
            if modifiers.ctrl {
                // The roll stores beats per pixel, so zooming in reduces the scale.
                self.view
                    .zoom(pointer.x.max(0.0), (-f64::from(rows) * 0.15).exp());
            } else if modifiers.shift {
                self.view.scroll(-f64::from(rows) * self.view.step(), 0);
            } else if modifiers.alt {
                let y = pointer.y.clamp(0.0, self.size.y);
                let pitch = self.view.pitch_at(y);
                self.row_scale = (self.row_scale * (rows / 4.0).exp2()).clamp(0.5, 2.0);
                self.view.row_height = base_height * self.row_scale;
                self.view
                    .scroll(0.0, i16::from(pitch) - i16::from(self.view.pitch_at(y)));
            } else {
                self.wheel_rows += rows;
                let whole = self.wheel_rows.trunc();
                self.wheel_rows -= whole;
                self.view.scroll(0.0, whole as i16);
            }
        }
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
