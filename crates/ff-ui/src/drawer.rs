use std::{env, fs, io::Write, path::PathBuf};

use egui::{
    Context, CursorIcon, Frame, Margin, Panel, PointerButton, Rangef, Sense, Stroke, Ui, pos2, vec2,
};

use crate::{Palette, timeline};

const HANDLE: f32 = 8.0;
const STEP: f32 = 24.0;

#[derive(Debug)]
pub(crate) struct Drawer {
    pub(crate) open: bool,
    id: &'static str,
    min_rows: f32,
    pub(crate) size: DrawerHeight,
    drag: Option<(f32, f32)>, // Starting height and pointer y.
}

impl Drawer {
    pub(crate) fn detail() -> Self {
        Self::new("drawer", 260.0, 8.0)
    }

    pub(crate) fn mixer() -> Self {
        // Fit tall meters and controls at the default text size.
        Self::new("mixer-panel", 256.0, 5.0)
    }

    fn new(id: &'static str, default_height: f32, min_rows: f32) -> Self {
        Self {
            open: false,
            id,
            min_rows,
            size: DrawerHeight::new(default_height),
            drag: None,
        }
    }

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

    pub(crate) fn switch_height(&mut self, inactive: &mut DrawerHeight) {
        self.cancel_drag();
        std::mem::swap(&mut self.size, inactive);
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.cancel_drag();
    }

    /// Divide available height between these two drawers (bottom first) and the arrangement.
    pub(crate) fn limits(
        &self,
        upper: &Self,
        ctx: &Context,
        space: f32,
        row: f32,
    ) -> (Rangef, Rangef) {
        let share = space / f32::from(1 + u8::from(self.open) + u8::from(upper.open));
        let arrangement = timeline::preferred_row_height(row) * (timeline::MIN_LANES + 1) as f32;
        let budget = space - arrangement.min(share);
        let minimum = |drawer: &Self| {
            if drawer.open {
                (row * drawer.min_rows + HANDLE).min(share)
            } else {
                0.0
            }
        };
        let bottom_min = minimum(self);
        let upper_min = minimum(upper);
        // The bottom panel gets its requested height first, but can't crowd out the roll.
        let bottom = Rangef::new(bottom_min, (budget - upper_min).max(bottom_min));
        let used = if self.open {
            self.height(ctx, bottom)
        } else {
            0.0
        };
        (
            bottom,
            Rangef::new(upper_min, (budget - used).max(upper_min)),
        )
    }

    pub(crate) fn show<R>(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        enabled: bool,
        limits: Rangef,
        draw: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        if !enabled {
            self.cancel_drag();
        }
        let height = self.height(ui.ctx(), limits);
        Panel::bottom(self.id)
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

    fn height(&self, ctx: &Context, limits: Rangef) -> f32 {
        let height = self.drag.map_or(self.size.preferred, |(height, origin)| {
            let y = ctx.input(|input| input.pointer.interact_pos().map_or(origin, |pos| pos.y));
            height + origin - y
        });
        limits.clamp(height)
    }

    pub(crate) fn nudge(&mut self, direction: i8, limits: Rangef) {
        if self.open && self.drag.is_none() {
            let current = limits.clamp(self.size.preferred);
            self.size
                .resize(current, limits.clamp(current + f32::from(direction) * STEP));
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
            self.size.resize(start, height);
        }
    }
}

#[derive(Debug)]
pub(crate) struct DrawerHeight {
    default: f32,
    preferred: f32,
    state_path: Option<PathBuf>,
}

impl DrawerHeight {
    pub(crate) fn new(default: f32) -> Self {
        Self {
            default,
            preferred: default,
            state_path: None,
        }
    }

    pub(crate) fn load(&mut self, path: PathBuf) {
        self.preferred = fs::read_to_string(&path)
            .ok()
            .and_then(|text| text.trim().parse::<f32>().ok())
            .filter(|height| height.is_finite() && *height > 0.0)
            .unwrap_or(self.default);
        self.state_path = Some(path);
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
