//! The track arrangement on a shared beat grid.

pub(crate) mod audio;
mod automation;
mod clip_paint;
mod clipboard;
mod input;
mod paint;
mod range;
pub mod view;

pub(crate) use clipboard::Clipboard;
pub(crate) use input::{AfterCommand, PointAction, TimelineAction};
pub(crate) use paint::PaintState;

use std::collections::{BTreeMap, BTreeSet};

use egui::Rect;
use ff_core::{Clip, Project, Ticks, Track, TrackKey, split_param_target};
use view::{Rows, View, clip_at};

use crate::param_catalog::ParamCatalog;

pub(crate) const MIN_LANES: usize = 3;

pub(crate) fn preferred_row_height(text_row: f32) -> f32 {
    text_row * 3.0
}

#[derive(Debug)]
pub(crate) struct Timeline {
    bar: u64,
    clip_anchor: Option<ClipAnchor>,
    clip_selection: Option<BTreeSet<String>>,
    time_range: Option<TimeRange>,
    clipboard: Clipboard,
    view: View,
    width: f32,
    row_scale: f32,
    drag: Option<input::Drag>,
    range_drag: Option<input::RangeDrag>,
    preview: Option<input::Preview>,
    automation_cursor: Option<Ticks>,
    breakpoint_drag: Option<automation::BreakpointDrag>,
    shown_targets: BTreeMap<TrackKey, String>,
    pub(crate) params: ParamCatalog,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TimeRange {
    pub(super) start: Ticks,
    pub(super) end: Ticks,
    pub(super) tracks: BTreeSet<TrackKey>,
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
            clip_selection: None,
            time_range: None,
            clipboard: Clipboard::default(),
            view: View::new(1.0),
            width: 0.0,
            row_scale: 1.0,
            drag: None,
            range_drag: None,
            preview: None,
            automation_cursor: None,
            breakpoint_drag: None,
            shown_targets: BTreeMap::new(),
            params: ParamCatalog::default(),
        }
    }
}

impl Timeline {
    pub(crate) fn escape(&mut self) {
        if !self.clear_time_range() {
            self.leave_automation_mode();
        }
    }

    pub(crate) fn clear_time_range(&mut self) -> bool {
        self.time_range.take().is_some()
    }

    pub(crate) fn clear_selection(&mut self) {
        self.time_range = None;
        self.clip_anchor = None;
        self.clip_selection = Some(BTreeSet::new());
    }

    pub(crate) fn clear_clip_selection(&mut self) {
        self.clip_selection = None;
        self.clip_anchor = None;
    }

    pub(crate) fn select_time_range(&mut self, range: TimeRange) {
        self.clip_selection = None;
        self.clip_anchor = None;
        self.time_range = Some(range);
    }

    pub(crate) fn select_clips(&mut self, ids: BTreeSet<String>, anchor: ClipAnchor) {
        self.bar = View::bar_of(anchor.start.beats());
        self.time_range = None;
        self.clip_selection = Some(ids);
        self.clip_anchor = Some(anchor);
    }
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
            .get(&track.key())
            .filter(|name| {
                split_param_target(name).is_none()
                    || track.automation().iter().any(|lane| lane.target() == *name)
                    || self.params.target(track, name).is_some()
            })
            .map_or("volume", String::as_str)
    }

    pub(crate) fn show_target(&mut self, track: TrackKey, target: String) {
        self.breakpoint_drag = None;
        self.shown_targets.insert(track, target);
    }

    fn next_target(&mut self, project: &Project, track: &Track) {
        let shown = self.shown_target(track);
        // Stored lanes follow creation order. Keep instrument controls ahead of inserts.
        let (inserts, controls): (Vec<_>, Vec<_>) = project
            .automation_targets(track)
            // Keep the quick cycle short: the original shortcuts and any
            // lanes already in the song. Search can reach the full catalog.
            .filter_map(|(name, _)| {
                let quick = match name.rsplit_once('.') {
                    None => name == "volume",
                    Some((owner, control)) => {
                        control == "cutoff"
                            || owner == "send"
                            || (owner.contains(".band") && matches!(control, "frequency" | "gain"))
                    }
                };
                (quick || track.automation().iter().any(|lane| lane.target() == name))
                    .then_some(name)
            })
            .partition(|name| split_param_target(name).is_some_and(|(id, _)| id.is_some()));
        let mut targets =
            controls
                .into_iter()
                .chain(inserts)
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
            self.show_target(track.key(), name);
        } else {
            self.shown_targets.remove(&track.key());
        }
    }

    pub(crate) fn layout(&mut self, pane: Rect, cell_width: f32) {
        self.view.set_cell_width(cell_width);
        self.width = pane.width();
    }

    pub(crate) fn rows(&self, ui: &egui::Ui, height: f32, preferred: f32) -> Rows {
        let ruler = preferred.min(height / (MIN_LANES + 1) as f32);
        Rows::new(ruler, (ruler * self.row_scale).min(height - ruler))
            .with_strip(clip_paint::strip_height(ui))
    }

    pub(crate) fn cursor_beat(&self) -> f64 {
        self.automation_cursor
            .map_or_else(|| View::beat_of_bar(self.bar), Ticks::beats)
    }

    pub(crate) fn chosen_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        let clip = self
            .anchored_clip(track)
            .or_else(|| clip_at(track, self.cursor_beat()));
        if let Some(selection) = &self.clip_selection {
            clip.filter(|clip| selection.contains(clip.id()))
                .or_else(|| {
                    track
                        .clips()
                        .iter()
                        .find(|clip| selection.contains(clip.id()))
                })
        } else {
            clip
        }
    }

    pub(crate) fn roll_clip<'a>(&self, track: &'a Track) -> Option<&'a Clip> {
        self.chosen_clip(track).or_else(|| {
            self.clip_selection
                .as_ref()
                .filter(|selection| selection.is_empty())
                .and_then(|_| clip_at(track, self.cursor_beat()))
        })
    }

    fn selected_clips<'a>(
        &self,
        tracks: &'a [std::sync::Arc<Track>],
        selected: Option<usize>,
    ) -> Vec<(usize, &'a Clip)> {
        if let Some(selection) = &self.clip_selection {
            tracks
                .iter()
                .enumerate()
                .flat_map(|(lane, track)| {
                    track
                        .clips()
                        .iter()
                        .filter(|clip| selection.contains(clip.id()))
                        .map(move |clip| (lane, clip))
                })
                .collect()
        } else {
            selected
                .and_then(|lane| self.chosen_clip(tracks.get(lane)?).map(|clip| (lane, clip)))
                .into_iter()
                .collect()
        }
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
        let passes = clip.loops();
        if clip.last_pass_length() == clip.length() {
            format!("{} ×{passes}", clip.id())
        } else {
            format!("{} ×{}+", clip.id(), passes - 1)
        }
    } else {
        clip.id().to_owned()
    }
}
