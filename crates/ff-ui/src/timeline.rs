//! The track arrangement on a shared beat grid.

mod audio;
mod automation;
mod clip_paint;
mod input;
mod paint;
pub mod view;

pub(crate) use input::{AfterCommand, PointAction, TimelineAction};
pub(crate) use paint::PaintState;

use std::collections::BTreeMap;

use egui::{Rect, pos2, vec2};
use ff_core::{Clip, Project, Ticks, Track};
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
    automation_cursor: Option<Ticks>,
    breakpoint_drag: Option<automation::BreakpointDrag>,
    shown_targets: BTreeMap<String, String>,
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
            automation_cursor: None,
            breakpoint_drag: None,
            shown_targets: BTreeMap::new(),
        }
    }
}

impl Timeline {
    pub(crate) fn in_automation_mode(&self) -> bool {
        self.automation_cursor.is_some()
    }

    pub(crate) fn leave_automation_mode(&mut self) {
        if let Some(cursor) = self.automation_cursor.take() {
            self.breakpoint_drag = None;
            self.follow_bar(View::bar_of(cursor.beats()), None);
        }
    }

    pub(crate) fn follow_automation_cursor(&mut self, beat: Ticks) {
        self.automation_cursor = Some(beat);
        self.view.show_beat(beat.beats(), self.width);
    }

    fn shown_target(&self, track: &Track) -> &str {
        self.shown_targets
            .get(track.id())
            .map_or("volume", String::as_str)
    }

    fn next_target(&mut self, project: &Project, track: &Track) {
        let shown = self.shown_target(track);
        let mut targets = project
            .automation_targets(track)
            .map(|(name, _)| name)
            .chain(track.automation().iter().filter_map(|lane| {
                let name = lane.target();
                project
                    .resolve_automation_target(track, name)
                    .is_none()
                    .then(|| name.to_owned())
            }));
        let next = targets
            .find(|name| name == shown)
            .and_then(|_| targets.next());
        if let Some(name) = next {
            self.shown_targets.insert(track.id().to_owned(), name);
        } else {
            self.shown_targets.remove(track.id());
        }
    }

    pub(crate) fn layout(&mut self, pane: Rect, cell_width: f32, lane_count: usize) {
        self.view.set_cell_width(cell_width);
        self.width = pane.width();
        self.lane_count = lane_count;
    }

    pub(crate) fn cursor_beat(&self) -> f64 {
        self.automation_cursor
            .map_or_else(|| View::beat_of_bar(self.bar), Ticks::beats)
    }

    pub(crate) fn chosen_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        self.anchored_clip(track)
            .or_else(|| clip_at(track, self.cursor_beat()))
    }

    fn anchored_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        let anchor = self.clip_anchor.as_ref()?;
        clip_at(track, anchor.start.beats()).filter(|clip| clip.id() == anchor.id)
    }

    pub(crate) fn header(&self, chosen: Option<&Clip>) -> String {
        if let Some(beat) = self.automation_cursor {
            return format!("bar {}", View::bar_of(beat.beats()));
        }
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
