//! The track arrangement on a shared beat grid.

mod paint;
pub mod view;

pub(crate) use paint::draw;

use egui::{Rect, pos2, vec2};

pub(crate) const LANES: usize = 8;

pub(crate) fn row(pane: Rect, height: f32, index: usize) -> Rect {
    Rect::from_min_size(
        pos2(pane.left(), pane.top() + height * index as f32),
        vec2(pane.width(), height),
    )
}
