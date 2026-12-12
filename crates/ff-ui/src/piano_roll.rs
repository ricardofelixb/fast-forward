//! Note editing in the timeline cursor's chosen clip.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::{Arc, Weak},
};

use egui::{Rect, Sense, Ui, Vec2};
use ff_core::{Clip, Kit, Note, Project, Scale, Ticks, Track};
use ff_engine::Status;
use serde_json::Value;

use crate::Palette;

mod input;
mod paint;
pub mod view;

#[derive(Debug, Default)]
pub(crate) struct Roll {
    editors: BTreeMap<ff_core::TrackKey, Editor>,
    active: Option<ff_core::TrackKey>,
    copied: BTreeSet<String>,
    load_generation: u64,
    velocity_hidden: bool,
}

struct Layout {
    outer: Rect,
    grid: Rect,
    lane: Option<Rect>,
}

impl Layout {
    fn new(outer: Rect, gutter: f32, row_height: f32, show_lane: bool) -> Self {
        let mut grid = Rect::from_min_max(outer.min + egui::vec2(gutter, row_height), outer.max);
        let lane_height = 4.0 * row_height;
        let lane = (show_lane && grid.height() >= 2.0 * lane_height + 1.0)
            .then(|| outer.with_min_y(outer.bottom() - lane_height));
        if let Some(lane) = lane {
            grid = grid.with_max_y(lane.top() - 1.0);
        }
        Self { outer, grid, lane }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub(crate) track: &'a Arc<Track>,
    pub(crate) clip: Option<&'a Clip>,
    pub(crate) kit: Option<&'a Kit>,
    pub(crate) scale: Option<Scale>,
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
    swing: u8,
    selected: BTreeSet<String>,
    snapshot: Weak<Track>,
    clip: Option<String>,
    range: Range<f64>,
    size: Vec2,
    drag: Option<input::Drag>,
    wheel_rows: f32,
    row_scale: f32,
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

    pub(crate) fn key(
        &mut self,
        key: KeyAction,
        target: Target<'_>,
        project: &Project,
        load_generation: u64,
    ) -> EditResult {
        if self.load_generation != load_generation {
            self.copied.clear();
            self.load_generation = load_generation;
        }
        if matches!(key, KeyAction::ToggleVelocityLane) {
            if self
                .editors
                .get(&target.track.key())
                .is_none_or(|editor| editor.drag.is_none())
            {
                self.velocity_hidden = !self.velocity_hidden;
            }
            return Ok(None);
        }
        let Some(editor) = self.editors.get_mut(&target.track.key()) else {
            // Key input can arrive before the first paint of a newly opened project.
            return Ok((matches!(key, KeyAction::Paste)
                && self.copied.is_empty()
                && target.clip.is_some())
            .then(|| Edit::Message(input::NOTHING_TO_PASTE.into())));
        };
        editor.sync(target);
        editor.keyboard(key, target, &mut self.copied, project)
    }

    pub(crate) fn quantize(&mut self, target: Option<Target<'_>>) -> EditResult {
        const EMPTY: &str = "Select notes to quantize";
        let Some((target, editor)) =
            target.and_then(|target| Some((target, self.editors.get_mut(&target.track.key())?)))
        else {
            return Ok(Some(Edit::Message(EMPTY.into())));
        };
        editor.sync(target);
        if editor.drag.is_some() {
            return Ok(None);
        }
        editor.timing(target.notes(), None, EMPTY)
    }

    pub(crate) fn committed(
        &mut self,
        track: ff_core::TrackKey,
        length: Option<Ticks>,
        reply: &Value,
    ) {
        if let Some(editor) = self.editors.get_mut(&track) {
            if let Some(ids) = reply.get("notes").and_then(Value::as_array) {
                editor.selected = ids
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
            } else if let Some(fixed) = reply.get("fixed").and_then(Value::as_array) {
                editor.selected = fixed
                    .iter()
                    .filter_map(|entry| entry.get("note").and_then(Value::as_str))
                    .map(str::to_owned)
                    .collect();
            } else if let Some(id) = reply.get("note").and_then(Value::as_str) {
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
        let (widget, rect) = ui.allocate_space(ui.available_size());
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_height = font.size + 6.0;
        let gutter = if target.is_some_and(|target| target.kit.is_some()) {
            (font.size * 10.5).min(rect.width() * 0.4)
        } else {
            font.size * 3.4
        };
        let layout = Layout::new(
            rect,
            gutter,
            row_height,
            target.is_some() && !self.velocity_hidden,
        );
        let grid = layout.grid;
        let response = ui.interact(rect.with_max_y(grid.bottom()), widget, sense);
        // Give the lane its own hit target so egui's click radius cannot reach the grid.
        let lane_response = layout.lane.map(|lane| {
            ui.interact(
                lane.with_min_y(grid.bottom()),
                widget.with("velocity"),
                sense,
            )
        });
        let key = target.map(|target| target.track.key());
        if self.active != key {
            if let Some(editor) = self.active.as_ref().and_then(|id| self.editors.get_mut(id)) {
                editor.drag = None;
            }
            self.active = key;
        }
        let lane_press = lane_response.as_ref().and_then(input::lane_press);
        let focus_on = |response: &egui::Response| response.clicked() || response.drag_started();
        if enabled
            && !*focused
            && (focus_on(&response)
                || lane_press.is_some()
                || lane_response.as_ref().is_some_and(focus_on))
        {
            *focused = true;
            ui.ctx().request_repaint();
        }
        let mut edit = Ok(None);
        if let Some(target) = target {
            let notes = target.notes();
            let editor = self.editors.entry(target.track.key()).or_insert_with(|| {
                let mut view = view::View::default();
                view.row_height = row_height;
                let pitch = view.center(notes, grid.height());
                Editor {
                    view,
                    cursor: (0.0, pitch),
                    length: Ticks::try_from(view.step())
                        .expect("the default grid is representable"),
                    swing: 0,
                    selected: BTreeSet::new(),
                    snapshot: Weak::new(),
                    clip: None,
                    range: 0.0..0.0,
                    size: grid.size(),
                    drag: None,
                    wheel_rows: 0.0,
                    row_scale: 1.0,
                }
            });
            editor.sync(target);
            editor.size = grid.size();
            editor.view.row_height = row_height * editor.row_scale;
            if enabled && grid.is_positive() {
                if let Some((at, extend)) = lane_press
                    && layout
                        .lane
                        .is_some_and(|lane| lane.with_min_x(grid.left()).contains(at))
                {
                    editor.press_stem(at, extend, grid, notes);
                }
                let lane_hover = lane_response.as_ref().and_then(egui::Response::hover_pos);
                edit = editor.pointer(&response, lane_hover, grid, target);
            } else {
                editor.drag = None;
            }
            paint::draw(ui, layout, editor, target, status, palette);
        }
        if *focused {
            outline(ui, rect, palette);
        }
        edit
    }
}

pub(crate) use ff_core::pitch_name;
pub(crate) use paint::outline;

#[cfg(test)]
mod tests {
    use egui::{Shape, vec2};
    use egui_kittest::Harness;
    use ff_core::Command;
    use ff_engine::{Session, audio::AudioOptions};

    use super::{Palette, Roll, Target};

    #[test]
    fn sounding_keys_follow_only_the_displayed_clip_at_fixed_transport_positions() {
        let handle = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .unwrap();
        for (name, args) in [
            ("track add", &["Lead"][..]),
            ("clip add", &["t1", "4", "4"]),
            ("clip loop", &["c1", "2"]),
            ("note add", &["t1", "C4", "5", "1"]),
            ("note add", &["t1", "D#4", "5.5", "1"]),
            ("clip add", &["t1", "12", "4"]),
            ("note add", &["t1", "C4", "12", "1"]),
        ] {
            let command = Command::parse_text(name, args).unwrap();
            handle.execute(command.into()).result.unwrap();
        }
        let project = handle.snapshot();
        let track = &project.tracks()[0];
        let target = Target {
            track,
            clip: track.clips().first(),
            kit: None,
            scale: None,
            bar: 4.0,
        };
        let palette = Palette::default();
        let colour = palette.track_colour(track.id());
        let mut status = handle.status();
        let mut roll = Roll::default();
        let mut ui = Harness::builder()
            .with_size(vec2(740.0, 440.0))
            .build_ui_state(
                |ui, state: &mut (f64, bool)| {
                    let (position, playing) = *state;
                    status.transport.position = position;
                    status.transport.playing = playing;
                    assert!(
                        roll.show(ui, Some(target), &status, &palette, true, &mut false)
                            .unwrap()
                            .is_none()
                    );
                },
                (4.0, true),
            );
        for (position, playing, keys, c_lit) in [
            (3.0, true, 0, false),
            (4.75, true, 0, false),
            (5.0, true, 1, true),
            (5.75, true, 2, true),
            (6.0, true, 1, false),
            (6.5, true, 0, false),
            (9.75, true, 2, true),
            (10.0, true, 1, false),
            (12.0, true, 0, false),
            (5.75, false, 0, false),
        ] {
            *ui.state_mut() = (position, playing);
            ui.step();
            let shapes = &ui.output().shapes;
            assert_eq!(
                shapes
                    .iter()
                    .filter(|clipped| {
                        matches!(&clipped.shape, Shape::Rect(key) if key.fill == colour
                    && key.stroke.is_empty() && key.rect.width() > 3.0)
                    })
                    .count(),
                keys,
                "at {position}, playing: {playing}"
            );
            assert!(shapes.iter().any(|clipped| {
                matches!(&clipped.shape, Shape::Text(label) if label.galley.text() == "C4"
                    && label.fallback_color == if c_lit { palette.on(colour) } else { palette.foreground })
            }), "C4 label at {position}, playing: {playing}");
        }
    }
}
