use egui::{
    Align, CursorIcon, Event, Id, Label, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    Rect, Response, Sense, TextStyle, Ui, WidgetInfo, vec2,
};
use ff_core::Command;

use super::{Mixer, Strip, controls::Control, meter::Fader, pan_label, zero_rounded_db};
use crate::{Palette, patch_panel::pill::paint_frame};

pub(super) fn pill_height(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Monospace) + 2.0
}

#[derive(Default)]
pub(crate) struct MixerInput {
    pub(super) control_clicked: bool,
    pub(crate) selected: Option<String>,
    pub(crate) inspect: bool,
    pub(crate) clear_peak: Option<String>,
    pub(crate) commands: Vec<Command>,
}

#[derive(Debug)]
pub(super) struct Drag {
    id: Id,
    origin: Pos2,
    value: Option<f64>,
    preview: Option<f64>,
}

#[derive(Debug)]
pub(super) struct PrimaryClick {
    id: Id,
    time: f64,
    pos: Pos2,
}

impl Mixer {
    fn double_click(&mut self, ui: &Ui, id: Id, pos: Pos2) -> bool {
        // egui's click count includes other mouse buttons.
        let time = ui.ctx().time();
        let double = self.last_click.take().is_some_and(|last| {
            ui.ctx().options(|options| {
                last.id == id
                    && time - last.time < options.input_options.max_double_click_delay
                    && pos.distance(last.pos) < options.input_options.max_click_dist
            })
        });
        if !double {
            self.last_click = Some(PrimaryClick { id, time, pos });
        }
        double
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(super) fn choose(&mut self, strip: Strip<'_>, row: usize, input: &mut MixerInput) {
        if input.selected.is_none() {
            self.row = row;
            input.selected = Some(strip.id().to_owned());
        }
    }

    pub(super) fn control_row(
        &mut self,
        ui: &mut Ui,
        strip: Strip<'_>,
        row: usize,
        control: Control<'_>,
        input: &mut MixerInput,
        palette: &Palette,
    ) -> Rect {
        let target = match control {
            Control::Volume => "volume",
            Control::Pan => "pan",
            Control::Drive => "drive",
            Control::Send(ret) => ret.id(),
        };
        let id = ui.make_persistent_id((strip.id(), target));
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), pill_height(ui) + 1.0));
        let rect = rect.shrink2(vec2(5.0, 0.0)).with_max_y(rect.bottom() - 1.0);
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let value = self.adjust(ui, &response, (strip, row, control), input, None);
        let value = if row == 0
            && let Some(drag) = &self.drag
            && drag.id == ui.make_persistent_id((strip.id(), "fader"))
        {
            drag.preview
        } else {
            value
        };
        let label = match control {
            Control::Volume => format!("{:.1} dB", zero_rounded_db(value.unwrap_or_default())),
            Control::Pan => pan_label(value.unwrap_or_default()),
            Control::Drive => format!("Drive {:.1}", zero_rounded_db(value.unwrap_or_default())),
            Control::Send(ret) => value.map_or_else(
                || format!("{} –", ret.id()),
                |db| format!("{} {:.1}", ret.id(), zero_rounded_db(db)),
            ),
        };
        paint_frame(ui, &response, palette, response.dragged());
        ui.put(
            rect.shrink2(vec2(3.0, 1.0)),
            Label::new(label)
                .truncate()
                .halign(Align::Center)
                .selectable(false),
        );
        rect
    }

    pub(super) fn fader(
        &mut self,
        ui: &Ui,
        strip: Strip<'_>,
        fader: &Fader,
        input: &mut MixerInput,
        palette: &Palette,
    ) {
        let id = ui.make_persistent_id((strip.id(), "fader"));
        let response = ui.interact(fader.rect, id, Sense::click_and_drag());
        let shown = self.adjust(
            ui,
            &response,
            (strip, 0, Control::Volume),
            input,
            Some(fader),
        );
        let pill = ui.make_persistent_id((strip.id(), "volume"));
        let value = self
            .drag
            .as_ref()
            .filter(|drag| drag.id == pill)
            .and_then(|drag| drag.preview)
            .or(shown)
            .unwrap_or_default();
        response.widget_info(|| {
            WidgetInfo::slider(
                response.enabled(),
                value,
                format!("Volume fader {}", strip.id()),
            )
        });
        fader.paint(ui, value, response.hovered() || response.dragged(), palette);
        response.on_hover_cursor(CursorIcon::ResizeVertical);
    }

    fn adjust(
        &mut self,
        ui: &Ui,
        response: &Response,
        (strip, row, control): (Strip<'_>, usize, Control<'_>),
        input: &mut MixerInput,
        fader: Option<&Fader>,
    ) -> Option<f64> {
        let id = response.id;
        let mut value = control.value(strip);
        let fine = ui.input(|i| i.modifiers.shift);
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.last_click = None;
            self.drag = Some(Drag {
                id,
                origin,
                value,
                preview: value,
            });
        }
        if let Some(drag) = &mut self.drag
            && drag.id == id
            && let Some(pos) = response.interact_pointer_pos()
        {
            value = Some(if let Some(fader) = fader {
                fader.dragged(drag.value.unwrap_or_default(), drag.origin.y, pos.y, fine)
            } else {
                control.dragged(
                    drag.value,
                    (pos - drag.origin) * if fine { 0.1 } else { 1.0 },
                )
            });
            if drag.preview != value {
                drag.preview = value;
                ui.ctx().request_repaint();
            }
            if response.drag_stopped_by(PointerButton::Primary) {
                self.cancel_drag();
                self.choose(strip, row, input);
                input.commands.extend(control.command(strip, value));
            }
        } else if response.clicked_by(PointerButton::Primary) {
            input.control_clicked = true;
            self.choose(strip, row, input);
            if let Some(pos) = response.interact_pointer_pos() {
                if self.double_click(ui, id, pos) {
                    value = None;
                    input.commands.extend(control.command(strip, None));
                } else if let Some(fader) = fader
                    && !fine
                    && !fader.thumb(value.unwrap_or_default()).contains(pos)
                {
                    value = Some(fader.at(pos.y));
                    input.commands.extend(control.command(strip, value));
                }
            }
        } else if response.hovered() && self.drag.is_none() {
            for (direction, notches) in wheel(ui) {
                self.choose(strip, row, input);
                for _ in 0..notches {
                    let Some(next) = control.step(value, direction) else {
                        break;
                    };
                    value = Some(next);
                    input.commands.extend(control.command(strip, value));
                }
            }
        }
        value
    }
}

fn wheel(ui: &Ui) -> Vec<(f64, usize)> {
    ui.input_mut(|i| {
        let steps: Vec<_> = i
            .events
            .iter()
            .filter_map(|event| {
                let Event::MouseWheel {
                    delta,
                    unit,
                    source,
                    ..
                } = event
                else {
                    return None;
                };
                if delta.y == 0.0
                    || matches!(
                        source,
                        MouseWheelSource::Trackpad | MouseWheelSource::Momentum
                    )
                {
                    return None;
                }
                // Bound the work per raw event, even if a device reports a huge delta.
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "bounded positive whole notches"
                )]
                let notches = match unit {
                    MouseWheelUnit::Line => delta.y.abs().round().clamp(1.0, 67.0) as usize,
                    _ => 1,
                };
                Some((f64::from(delta.y.signum()), notches))
            })
            .collect();
        if !steps.is_empty() {
            i.smooth_scroll_delta.y = 0.0;
        }
        steps
    })
}
