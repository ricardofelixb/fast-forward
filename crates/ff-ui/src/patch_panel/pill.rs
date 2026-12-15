//! Reusable Ableton-style draggable monospace value pill.

use std::ops::RangeInclusive;

use egui::{
    Align, CursorIcon, Id, Key, Label, Modifiers, PointerButton, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, vec2,
};
use ff_core::Command;

use crate::{Palette, patch_panel::Edit, theme::show_focus};

/// Scrubbing response curve for a value pill drawn by [`PillState::show`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum PillScale {
    /// Linear scrubbing: dragging `px_per_step` vertically moves by `step` (or `fine_step` with Shift).
    Linear {
        step: f64,
        fine_step: f64,
        px_per_step: f64,
    },
    /// Logarithmic scrubbing across a positive range (e.g. frequencies, Q, attack/release).
    Log {
        span_px: f64,
        round: f64,
        fine_round: f64,
    },
}

impl PillScale {
    pub(crate) const fn linear(step: f64, fine_step: f64) -> Self {
        Self::Linear {
            step,
            fine_step,
            px_per_step: 4.0,
        }
    }

    pub(crate) const fn integer(px_per_step: f64) -> Self {
        Self::Linear {
            step: 1.0,
            fine_step: 1.0,
            px_per_step,
        }
    }

    pub(crate) const fn log(span_px: f64, round: f64, fine_round: f64) -> Self {
        Self::Log {
            span_px,
            round,
            fine_round,
        }
    }

    /// Advance `raw` by vertical upward pixel motion `up_px` (positive = up / increase),
    /// returning `(next_raw, quantized_value)` clamped to `range`.
    pub(crate) fn advance(
        self,
        raw: f64,
        up_px: f64,
        fine: bool,
        range: &RangeInclusive<f64>,
    ) -> (f64, f64) {
        let min = *range.start();
        let max = *range.end();
        if max <= min {
            return (min, min);
        }
        match self {
            Self::Linear {
                step,
                fine_step,
                px_per_step,
            } => {
                let quantum = if fine { fine_step } else { step };
                let delta = (up_px / px_per_step) * quantum;
                let next_raw = (raw + delta).clamp(min, max);
                let snapped = round_to(next_raw, quantum).clamp(min, max);
                (next_raw, snapped)
            }
            Self::Log {
                span_px,
                round,
                fine_round,
            } => {
                let lo = min.max(1e-6);
                let hi = max.max(lo);
                let ratio = (hi / lo).ln();
                if ratio <= 0.0 {
                    return (min, min);
                }
                let speed = if fine { 0.1 } else { 1.0 };
                let current_norm = (raw.clamp(lo, hi) / lo).ln() / ratio;
                let next_norm = (current_norm + (up_px / span_px) * speed).clamp(0.0, 1.0);
                let next_raw = (lo * (next_norm * ratio).exp()).clamp(min, max);
                let quantum = if fine { fine_round } else { round };
                let snapped = round_to(next_raw, quantum).clamp(min, max);
                (next_raw, snapped)
            }
        }
    }
}

/// A deferred double-click reset captured when a pill's first click opened the exact-value prompt.
#[derive(Debug)]
pub(crate) struct PillReset {
    pub(crate) rect: Rect,
    pub(crate) pos: Pos2,
    pub(crate) time: f64,
    pub(crate) command: Option<Command>,
    pub(crate) generation: Option<u64>,
    pub(crate) second_down: bool,
}

#[derive(Debug)]
struct PillDrag {
    id: Id,
    raw: f64,
    preview: f64,
    last_y: f32,
}

pub(crate) fn paint_frame(ui: &Ui, response: &Response, palette: &Palette, active: bool) {
    let fill = if active || response.hovered() {
        palette.lighter_background
    } else {
        palette.dark_background
    };
    let border = if active {
        palette.accent()
    } else {
        palette.muted
    };
    ui.painter().rect(
        response.rect,
        0.0,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
}

/// Drag state shared by a panel's value pills.
#[derive(Debug, Default)]
pub(crate) struct PillState {
    drag: Option<PillDrag>,
}

impl PillState {
    pub(crate) fn active(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(crate) fn finish_if_released(&mut self, ui: &Ui) {
        if !ui.input(|input| input.pointer.primary_down()) {
            self.drag = None;
        }
    }

    /// Preview value for a currently dragged pill, if any.
    pub(crate) fn preview_for(&self, id: Id) -> Option<f64> {
        self.drag
            .as_ref()
            .filter(|drag| drag.id == id)
            .map(|drag| drag.preview)
    }

    /// Draw a reusable TUI value pill and return its interaction outcome.
    #[expect(
        clippy::too_many_arguments,
        reason = "pill specification takes value, bounds, scale, label, width, and formatter"
    )]
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        label_id: Option<Id>,
        current: f64,
        range: RangeInclusive<f64>,
        scale: PillScale,
        min_width: f32,
        palette: &Palette,
        format: impl FnOnce(f64) -> String,
    ) -> (Response, PillOutcome) {
        let height = ui.text_style_height(&TextStyle::Monospace) + 4.0;
        let desired = vec2(min_width.max(44.0), height);
        let (_, rect) = ui.allocate_space(desired);
        let (response, shown, outcome) = self.interact(ui, rect, id, current, range, scale);
        let response = if let Some(label_id) = label_id {
            response.labelled_by(label_id)
        } else {
            response
        };
        let active = response.dragged() || response.has_focus();
        paint_frame(ui, &response, palette, active);
        let text = format(shown);
        response.widget_info(|| WidgetInfo::slider(response.enabled(), shown, ""));
        ui.put(
            rect.shrink2(vec2(4.0, 1.0)),
            Label::new(text)
                .truncate()
                .halign(Align::Center)
                .selectable(false),
        );
        show_focus(ui, &response);
        (response, outcome)
    }

    /// Use the same gesture in a fixed cell with its own painting.
    pub(crate) fn interact(
        &mut self,
        ui: &Ui,
        rect: Rect,
        id: Id,
        current: f64,
        range: RangeInclusive<f64>,
        scale: PillScale,
    ) -> (Response, f64, PillOutcome) {
        let mut shown = current;
        let mut outcome = PillOutcome::None;
        let response = ui
            .interact(rect, id, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeVertical);
        let primary = PointerButton::Primary;
        if ui.is_enabled()
            && response.drag_started_by(primary)
            && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        {
            self.drag = Some(PillDrag {
                id,
                raw: current,
                preview: current,
                last_y: origin.y,
            });
        }

        let is_dragging = self.drag.as_ref().is_some_and(|drag| drag.id == id);
        if is_dragging {
            let fine = ui.input(|input| input.modifiers.shift);
            if let Some(pos) = response.interact_pointer_pos()
                && let Some(drag) = self.drag.as_mut()
            {
                let up_px = f64::from(drag.last_y - pos.y);
                if up_px.abs() > 0.0 {
                    let (next_raw, snapped) = scale.advance(drag.raw, up_px, fine, &range);
                    drag.raw = next_raw;
                    drag.preview = snapped;
                    drag.last_y = pos.y;
                }
                shown = drag.preview;
            }
            if response.drag_stopped_by(primary)
                && let Some(drag) = self.drag.take()
            {
                shown = drag.preview;
                if (drag.preview - current).abs() > 1e-9 {
                    outcome = PillOutcome::Commit(drag.preview);
                }
            } else if !ui.is_enabled() {
                self.drag = None;
            }
        } else if ui.is_enabled() {
            if response.clicked_by(primary) {
                let pos = response
                    .interact_pointer_pos()
                    .unwrap_or_else(|| rect.center());
                outcome = PillOutcome::Prompt {
                    rect,
                    pos,
                    time: ui.ctx().time(),
                };
            } else if response.has_focus()
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
            {
                outcome = PillOutcome::PromptKeyboard;
            }
        }

        (response, shown, outcome)
    }
}

/// Interaction result emitted by [`PillState::show`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum PillOutcome {
    None,
    Commit(f64),
    Prompt { rect: Rect, pos: Pos2, time: f64 },
    PromptKeyboard,
}

impl PillOutcome {
    /// Bind an exact-entry gesture to its command and optional double-click reset.
    pub(crate) fn prompt(
        self,
        prefix: String,
        value: Option<String>,
        generation: u64,
        command: Option<Command>,
    ) -> Option<Edit> {
        let generation = Some(generation);
        let reset = match self {
            Self::Prompt { rect, pos, time } => Some(PillReset {
                rect,
                pos,
                time,
                command,
                generation,
                second_down: false,
            }),
            Self::PromptKeyboard => None,
            Self::None | Self::Commit(_) => return None,
        };
        Some(Edit::Prompt {
            prefix,
            value,
            generation,
            reset,
        })
    }
}

fn round_to(value: f64, step: f64) -> f64 {
    if step <= 0.0 {
        return value;
    }
    let rounded = (value / step).round() * step;
    // Strip binary floating-point residue (e.g. 0.30000000000000004 -> 0.3).
    let clean = format!("{rounded:.6}").parse::<f64>().unwrap_or(rounded);
    if clean == 0.0 { 0.0 } else { clean }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_scale_scrubs_up_down_and_supports_fine_steps() {
        let scale = PillScale::linear(0.5, 0.05);
        let range = -60.0..=12.0;

        let (raw, val) = scale.advance(0.0, 16.0, false, &range);
        assert!((val - 2.0).abs() < 1e-9);
        assert!((raw - 2.0).abs() < 1e-9);

        // Shift mid-drag continues smoothly from raw without jumping.
        let (raw2, val2) = scale.advance(raw, 16.0, true, &range);
        assert!((val2 - 2.2).abs() < 1e-9);
        assert!((raw2 - 2.2).abs() < 1e-9);

        // Dragging down clamps cleanly at minimum.
        let (_, low) = scale.advance(val2, -1000.0, false, &range);
        assert!((low - -60.0).abs() < 1e-9);
    }

    #[test]
    fn log_scale_sweeps_frequencies_proportionally_and_fine_is_ten_times_slower() {
        let scale = PillScale::log(200.0, 1.0, 0.1);
        let range = 20.0..=20_000.0;

        // 1/3 of the log span from 20 to 20_000 is 1 decade (×10).
        let span_one_decade = 200.0 / 3.0;
        let (_, from_20) = scale.advance(20.0, span_one_decade, false, &range);
        let (_, from_200) = scale.advance(200.0, span_one_decade, false, &range);
        assert!((from_20 - 200.0).abs() <= 1.0);
        assert!((from_200 - 2000.0).abs() <= 1.0);

        // Fine mode advances 1/10th as far in log space.
        let (_, fine) = scale.advance(1000.0, 20.0, true, &range);
        let (_, coarse) = scale.advance(1000.0, 20.0, false, &range);
        assert!(fine > 1000.0 && fine < coarse);
        assert!((fine - 1000.0) < (coarse - 1000.0) * 0.15);
    }
}
