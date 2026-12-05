//! The track arrangement on a shared beat grid.

mod input;
mod paint;
pub mod view;

pub(crate) use input::{AfterCommand, PointAction, TimelineAction};

use egui::{Rect, pos2, vec2};
use ff_core::{Clip, Ticks, Track};
use view::{View, clip_at};

pub(crate) const MIN_LANES: usize = 3;

pub(crate) fn preferred_row_height(text_row: f32) -> f32 {
    text_row * 3.0
}

#[derive(Debug)]
pub(crate) struct Timeline {
    bar: u64,
    clip_anchor: Option<ClipAnchor>,
    view: View,
    width: f32,
    lane_count: usize,
    drag: Option<input::Drag>,
    preview: Option<input::Preview>,
}

#[derive(Debug)]
pub(crate) struct ClipAnchor {
    id: String,
    start: Ticks,
}

#[derive(Clone, Copy)]
pub(crate) struct Selection<'a> {
    pub(crate) lane: usize,
    pub(crate) clip: Option<&'a Clip>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            bar: 1,
            clip_anchor: None,
            view: View::new(1.0),
            width: 0.0,
            lane_count: MIN_LANES,
            drag: None,
            preview: None,
        }
    }
}

impl Timeline {
    pub(crate) fn layout(&mut self, pane: Rect, cell_width: f32, lane_count: usize) {
        self.view.set_cell_width(cell_width);
        self.width = pane.width();
        self.lane_count = lane_count;
    }

    pub(crate) fn cursor_beat(&self) -> f64 {
        View::beat_of_bar(self.bar)
    }

    pub(crate) fn chosen_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        self.anchored_clip(track)
            .or_else(|| clip_at(track, self.cursor_beat()))
    }

    fn anchored_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        let anchor = self.clip_anchor.as_ref()?;
        clip_at(track, anchor.start.beats()).filter(|clip| clip.id() == anchor.id)
    }

    pub(crate) fn selection<'a>(&self, lane: usize, track: &'a Track) -> Selection<'a> {
        Selection {
            lane,
            clip: self.chosen_clip(track),
        }
    }

    pub(crate) fn header(&self, chosen: Option<&Clip>) -> String {
        let bar = self.bar;
        match chosen {
            Some(clip) => format!("bar {bar}  {}", clip_label(clip)),
            None => format!("bar {bar}"),
        }
    }
}

fn clip_label(clip: &Clip) -> String {
    if clip.loops() > 1 {
        format!("{} ×{}", clip.id(), clip.loops())
    } else {
        clip.id().to_owned()
    }
}

pub(crate) fn row(pane: Rect, height: f32, index: usize) -> Rect {
    Rect::from_min_size(
        pos2(pane.left(), pane.top() + height * index as f32),
        vec2(pane.width(), height),
    )
}
