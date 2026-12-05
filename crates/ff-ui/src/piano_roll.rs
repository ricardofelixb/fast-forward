//! Note editing in the selected track's pitch and time grid.

use std::collections::BTreeMap;

use egui::{Rect, Sense, Ui};
use ff_core::Track;
use ff_engine::Status;

use crate::Palette;

mod paint;
pub mod view;

#[derive(Debug, Default)]
pub(crate) struct Roll {
    pub(crate) focused: bool,
    editors: BTreeMap<String, Editor>,
}

#[derive(Debug, Default)]
struct Editor {
    view: view::View,
    cursor: (f64, u8),
}

impl Roll {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        track: Option<&Track>,
        status: &Status,
        palette: &Palette,
    ) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        if let Some(track) = track {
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
                    let pitch = view.center(track.notes(), grid.height());
                    Editor {
                        view,
                        cursor: (0.0, pitch),
                    }
                });
            editor.view.row_height = font.size + 6.0;
            paint::draw(ui, grid, editor, track.notes(), status, palette);
        }
        if self.focused {
            outline(ui, rect, palette);
        }
    }
}

pub(crate) use paint::outline;
