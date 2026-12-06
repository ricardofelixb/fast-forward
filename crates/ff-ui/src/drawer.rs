use std::{env, fs, io::Write, path::PathBuf};

use egui::{
    Context, CursorIcon, Frame, Margin, Panel, PointerButton, Sense, Stroke, Ui, pos2, vec2,
};

use crate::{Palette, timeline};

const DEFAULT_HEIGHT: f32 = 260.0;
const HANDLE: f32 = 8.0;
const STEP: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrawerContent {
    #[default]
    Roll,
    Mixer,
}

#[derive(Debug)]
pub(crate) struct Drawer {
    pub(crate) open: bool,
    pub(crate) content: DrawerContent,
    preferred: f32,
    state_path: Option<PathBuf>,
    drag: Option<(f32, f32)>, // Starting height and pointer y.
}

impl Default for Drawer {
    fn default() -> Self {
        Self {
            open: false,
            content: DrawerContent::default(),
            preferred: DEFAULT_HEIGHT,
            state_path: None,
            drag: None,
        }
    }
}

impl Drawer {
    pub(crate) fn desktop_state_path() -> Option<PathBuf> {
        let absolute_dir = |name| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        absolute_dir("XDG_STATE_HOME")
            .or_else(|| absolute_dir("HOME").map(|home| home.join(".local/state")))
            .map(|state| state.join("fast-forward/drawer-height"))
    }

    pub(crate) fn load_height(&mut self, path: PathBuf) {
        self.preferred = fs::read_to_string(&path)
            .ok()
            .and_then(|text| text.trim().parse::<f32>().ok())
            .filter(|height| height.is_finite() && *height > 0.0)
            .unwrap_or(DEFAULT_HEIGHT);
        self.state_path = Some(path);
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(crate) fn show<R>(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        enabled: bool,
        draw: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        if !enabled {
            self.cancel_drag();
        }
        let height = self.height(
            ui.ctx(),
            ui.available_height(),
            ui.spacing().interact_size.y,
        );
        Panel::bottom("drawer")
            .exact_size(height)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .inner_margin(Margin::symmetric(8, 0))
                    .fill(palette.background),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.handle(ui, palette, enabled, height);
                draw(ui)
            })
            .inner
    }

    fn height(&self, ctx: &Context, space: f32, row: f32) -> f32 {
        let height = self.drag.map_or(self.preferred, |(height, origin)| {
            let y = ctx.input(|input| input.pointer.interact_pos().map_or(origin, |pos| pos.y));
            height + origin - y
        });
        clamp(height, space, row)
    }

    pub(crate) fn nudge(&mut self, direction: i8, space: f32, row: f32) {
        if self.open && self.drag.is_none() {
            let current = clamp(self.preferred, space, row);
            self.resize(
                current,
                clamp(current + f32::from(direction) * STEP, space, row),
            );
        }
    }

    fn handle(&mut self, ui: &mut Ui, palette: &Palette, enabled: bool, height: f32) {
        let sense = if enabled {
            Sense::drag()
        } else {
            Sense::hover()
        };
        let (edge, response) = ui.allocate_exact_size(vec2(ui.available_width(), HANDLE), sense);
        let response = response.on_hover_cursor(CursorIcon::ResizeVertical);
        let highlighted = enabled && (response.hovered() || self.drag.is_some());
        ui.painter().hline(
            edge.x_range(),
            edge.center().y,
            Stroke::new(1.0, palette.selection),
        );
        let center = edge.center();
        ui.painter().line_segment(
            [
                pos2(center.x - 16.0, center.y),
                pos2(center.x + 16.0, center.y),
            ],
            Stroke::new(
                2.0,
                if highlighted {
                    palette.accent()
                } else {
                    palette.dark_foreground
                },
            ),
        );
        if enabled && response.drag_started_by(PointerButton::Primary) {
            self.drag = ui.input(|input| input.pointer.press_origin().map(|pos| (height, pos.y)));
            ui.ctx().request_repaint();
        } else if response.drag_stopped()
            && let Some((start, _)) = self.drag.take()
        {
            self.resize(start, height);
        }
    }

    fn resize(&mut self, current: f32, next: f32) {
        if (current - next).abs() < 0.5 {
            return;
        }
        self.preferred = next;
        if let Some(path) = &self.state_path {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                && fs::create_dir_all(parent).is_err()
            {
                return;
            }
            drop(ff_core::write_atomic(path, true, |file| {
                writeln!(file, "{next}")
            }));
        }
    }
}

fn clamp(height: f32, space: f32, row: f32) -> f32 {
    let half = space * 0.5;
    let min = (row * 8.0 + HANDLE).min(half);
    let arrangement = timeline::preferred_row_height(row) * (timeline::MIN_LANES + 1) as f32;
    let max = (space - arrangement).max(half);
    height.clamp(min, max)
}
