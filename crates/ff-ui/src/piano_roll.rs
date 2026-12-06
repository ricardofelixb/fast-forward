//! Note editing in the timeline cursor's chosen clip.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::{Arc, Weak},
};

use egui::{Rect, Sense, Ui, Vec2};
use ff_core::{Clip, Note, Ticks, Track};
use ff_engine::Status;
use serde_json::Value;

use crate::Palette;

mod input;
mod paint;
pub mod view;

#[derive(Debug, Default)]
pub(crate) struct Roll {
    editors: BTreeMap<String, Editor>,
    active: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub(crate) track: &'a Arc<Track>,
    pub(crate) clip: Option<&'a Clip>,
    pub(crate) bar: f64,
}

impl<'a> Target<'a> {
    fn notes(self) -> &'a [Note] {
        self.clip.map_or(&[], Clip::notes)
    }

    fn range(self) -> Range<f64> {
        let start = self.clip.map_or(self.bar, |clip| clip.start().beats());
        let clips = self.track.clips();
        let next = clips.get(clips.partition_point(|clip| clip.start().beats() <= start));
        view::cursor_range(self.clip, self.bar, next.map(|clip| clip.start().beats()))
    }
}

#[derive(Debug)]
struct Editor {
    view: view::View,
    cursor: (f64, u8),
    length: Ticks,
    selected: BTreeSet<String>,
    snapshot: Weak<Track>,
    clip: Option<String>,
    range: Range<f64>,
    size: Vec2,
    drag: Option<input::Drag>,
    wheel_rows: f32,
}

impl Editor {
    fn sync(&mut self, target: Target<'_>) {
        let range = target.range();
        let clip = target.clip.map(Clip::id);
        let changed =
            self.clip.as_deref() != clip || !self.range.start.total_cmp(&range.start).is_eq();
        if changed {
            self.view.first_beat = range.start;
            self.clip = clip.map(str::to_owned);
            self.drag = None;
        }
        self.range = range;
        self.cursor.0 = if self.range.contains(&self.cursor.0) {
            self.bound_cursor(self.cursor.0)
        } else {
            self.range.start
        };
        let snapshot = Arc::downgrade(target.track);
        if changed || !self.snapshot.ptr_eq(&snapshot) {
            if !self.selected.is_empty() {
                self.selected = target
                    .notes()
                    .iter()
                    .filter(|note| self.selected.contains(note.id()))
                    .map(|note| note.id().to_owned())
                    .collect();
            }
            self.snapshot = snapshot;
        }
    }

    fn last_start(&self) -> f64 {
        // Note commands round to ticks, so a beat just below the end is not enough.
        (self.range.end - Ticks::ONE.beats()).max(self.range.start)
    }

    fn bound_cursor(&self, beat: f64) -> f64 {
        beat.clamp(self.range.start, self.last_start())
    }
}

pub(crate) use input::{Edit, EditResult, KeyAction, pressed};

impl Roll {
    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|id| self.editors.get_mut(id))
            .is_some_and(|editor| editor.drag.take().is_some())
    }

    pub(crate) fn key(&mut self, key: KeyAction, target: Target<'_>) -> EditResult {
        let Some(editor) = self.editors.get_mut(target.track.id()) else {
            return Ok(None);
        };
        editor.sync(target);
        editor.keyboard(key, target.track.id(), target.notes())
    }

    pub(crate) fn committed(&mut self, track: &str, length: Option<Ticks>, reply: &Value) {
        if let Some(editor) = self.editors.get_mut(track) {
            if let Some(id) = reply.get("note").and_then(Value::as_str) {
                editor.selected = BTreeSet::from([id.into()]);
            }
            if let Some(length) = length {
                editor.length = length;
            }
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        target: Option<Target<'_>>,
        status: &Status,
        palette: &Palette,
        enabled: bool,
        focused: &mut bool,
    ) -> EditResult {
        let sense = if enabled {
            Sense::CLICK | Sense::DRAG
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), sense);
        let id = target.map(|target| target.track.id());
        if self.active.as_deref() != id {
            if let Some(editor) = self.active.as_ref().and_then(|id| self.editors.get_mut(id)) {
                editor.drag = None;
            }
            self.active = id.map(str::to_owned);
        }
        if enabled && (response.clicked() || response.drag_started()) && !*focused {
            *focused = true;
            ui.ctx().request_repaint();
        }
        let mut edit = Ok(None);
        if let Some(target) = target {
            let notes = target.notes();
            let track = target.track.id();
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let grid = Rect::from_min_max(
                rect.min + egui::vec2(font.size * 3.4, font.size + 6.0),
                rect.max,
            );
            let editor = self.editors.entry(track.to_owned()).or_insert_with(|| {
                let mut view = view::View::default();
                view.row_height = font.size + 6.0;
                let pitch = view.center(notes, grid.height());
                Editor {
                    view,
                    cursor: (0.0, pitch),
                    length: Ticks::try_from(view.step())
                        .expect("the default grid is representable"),
                    selected: BTreeSet::new(),
                    snapshot: Weak::new(),
                    clip: None,
                    range: 0.0..0.0,
                    size: grid.size(),
                    drag: None,
                    wheel_rows: 0.0,
                }
            });
            editor.sync(target);
            editor.size = grid.size();
            editor.view.row_height = font.size + 6.0;
            if enabled && grid.is_positive() {
                edit = editor.pointer(&response, grid, track, notes);
            } else {
                editor.drag = None;
            }
            paint::draw(
                ui,
                (rect, grid),
                editor,
                target.clip,
                status,
                palette,
                palette.track_colour(track),
            );
        }
        if *focused {
            outline(ui, rect, palette);
        }
        edit
    }
}

pub(crate) use paint::{outline, pitch_name};
