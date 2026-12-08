use egui::{
    Align, Event, Id, Label, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, Sense,
    TextStyle, Ui, vec2,
};
use ff_core::Command;

use super::{Mixer, Strip, controls::Control, pan_label};

#[derive(Default)]
pub(crate) struct MixerInput {
    pub(super) control_clicked: bool,
    pub(crate) focused: bool,
    pub(crate) commands: Vec<Command>,
}

#[derive(Debug)]
pub(super) struct Drag {
    id: Id,
    origin: Pos2,
    value: Option<f64>,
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
        if input.focused {
            return;
        }
        self.selected = Some(strip.id().to_owned());
        self.row = row;
        input.focused = true;
        input.commands.extend(strip.arm());
    }

    pub(super) fn control_row(
        &mut self,
        ui: &mut Ui,
        strip: Strip<'_>,
        row: usize,
        control: Control<'_>,
        input: &mut MixerInput,
    ) -> Rect {
        let target = match control {
            Control::Volume => "volume",
            Control::Pan => "pan",
            Control::Drive => "drive",
            Control::Send(ret) => ret.id(),
        };
        let id = ui.make_persistent_id((strip.id(), target));
        let (_, rect) = ui.allocate_space(vec2(
            ui.available_width(),
            ui.text_style_height(&TextStyle::Monospace),
        ));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let mut value = control.value(strip);
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.last_click = None;
            self.drag = Some(Drag { id, origin, value });
        }
        if let Some(drag) = &self.drag
            && drag.id == id
            && let Some(pos) = response.interact_pointer_pos()
        {
            value = Some(control.dragged(drag.value, pos - drag.origin));
            if response.drag_stopped_by(PointerButton::Primary) {
                self.cancel_drag();
                self.choose(strip, row, input);
                input.commands.extend(control.command(strip, value));
            }
        } else if response.clicked_by(PointerButton::Primary) {
            input.control_clicked = true;
            self.choose(strip, row, input);
            if let Some(pos) = response.interact_pointer_pos()
                && self.double_click(ui, id, pos)
            {
                input.commands.extend(control.command(strip, None));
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
        let label = match control {
            Control::Volume => format!("{:.1} dB", value.unwrap_or_default()),
            Control::Pan => pan_label(value.unwrap_or_default()),
            Control::Drive => format!("Drive {:.1}", value.unwrap_or_default()),
            Control::Send(ret) => {
                value.map_or_else(|| "–".into(), |db| format!("{} {db:.1}", ret.id()))
            }
        };
        ui.put(
            rect,
            Label::new(label)
                .truncate()
                .halign(Align::Center)
                .selectable(false),
        );
        rect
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
