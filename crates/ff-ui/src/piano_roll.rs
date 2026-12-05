//! Note editing in the selected track's pitch and time grid.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

use egui::{Rect, Sense, Ui, Vec2};
use ff_core::{Ticks, Track};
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

#[derive(Debug)]
struct Editor {
    view: view::View,
    cursor: (f64, u8),
    length: Ticks,
    selected: BTreeSet<String>,
    snapshot: Weak<Track>,
    size: Vec2,
    drag: Option<input::Drag>,
    wheel_rows: f32,
}

impl Editor {
    fn sync(&mut self, track: &Arc<Track>) {
        let snapshot = Arc::downgrade(track);
        if !self.snapshot.ptr_eq(&snapshot) {
            self.selected = track
                .clips()
                .iter()
                .flat_map(ff_core::Clip::notes)
                .filter(|note| self.selected.contains(note.id()))
                .map(|note| note.id().to_owned())
                .collect();
            self.snapshot = snapshot;
        }
    }
}

pub(crate) use input::{Edit, EditResult, KeyAction, pressed};

impl Roll {
    pub(crate) fn key(&mut self, key: KeyAction, track: &Arc<Track>) -> EditResult {
        let Some(editor) = self.editors.get_mut(track.id()) else {
            return Ok(None);
        };
        editor.sync(track);
        editor.keyboard(key, track)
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
        track: Option<&Arc<Track>>,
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
        let id = track.map(|track| track.id());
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
        if let Some(track) = track {
            let notes = track.notes();
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let grid = Rect::from_min_max(
                rect.min + egui::vec2(font.size * 3.4, font.size + 6.0),
                rect.max,
            );
            let editor = self
                .editors
                .entry(track.id().to_owned())
                .or_insert_with(|| {
                    let mut view = view::View::default();
                    view.row_height = font.size + 6.0;
                    let pitch = view.center(&notes, grid.height());
                    Editor {
                        view,
                        cursor: (0.0, pitch),
                        length: Ticks::try_from(view.step())
                            .expect("the default grid is representable"),
                        selected: BTreeSet::new(),
                        snapshot: Arc::downgrade(track),
                        size: grid.size(),
                        drag: None,
                        wheel_rows: 0.0,
                    }
                });
            editor.sync(track);
            editor.size = grid.size();
            editor.view.row_height = font.size + 6.0;
            if enabled && grid.is_positive() {
                edit = editor.pointer(&response, grid, track.id(), &notes);
            } else {
                editor.drag = None;
            }
            paint::draw(ui, grid, editor, &notes, status, palette);
        }
        if *focused {
            outline(ui, rect, palette);
        }
        edit
    }
}

pub(crate) use paint::{outline, pitch_name};
