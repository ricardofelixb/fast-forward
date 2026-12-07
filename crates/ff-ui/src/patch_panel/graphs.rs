use egui::{
    CursorIcon, Id, PointerButton, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ff_core::{Block, BlockKind, BlockParamType};
use serde_json::Value;

use super::round_to_catalog_precision;
use crate::Palette;

pub(super) type Values = Vec<(&'static str, Value)>;

#[derive(Debug)]
pub(super) struct Drag {
    id: Id,
    origin: Pos2,
    size: Vec2,
}

impl Drag {
    pub(super) fn update(
        active: &mut Option<Self>,
        response: &Response,
        plot: Rect,
    ) -> Option<(Vec2, bool)> {
        let primary = PointerButton::Primary;
        if response.drag_started_by(primary)
            && let Some(origin) = response.ctx.input(|input| input.pointer.press_origin())
        {
            *active = Some(Self {
                id: response.id,
                origin,
                size: plot.size(),
            });
        }
        let drag = active.as_ref().filter(|drag| drag.id == response.id)?;
        let delta = response
            .interact_pointer_pos()
            .map(|pos| (pos - drag.origin) / drag.size);
        let finished = response.drag_stopped_by(primary);
        if finished {
            *active = None;
        }
        delta.map(|delta| (delta, finished))
    }
}

#[derive(Default)]
pub(super) struct Interaction {
    pub(super) select: Option<&'static str>,
    pub(super) values: Values,
    pub(super) commit: bool,
}

impl Interaction {
    fn drag(
        response: &Response,
        plot: Rect,
        drag: &mut Option<Drag>,
        param: &'static str,
        values: impl FnOnce(Vec2) -> Values,
    ) -> Self {
        let Some((delta, commit)) = Drag::update(drag, response, plot) else {
            return Self::default();
        };
        Self {
            select: response
                .drag_started_by(PointerButton::Primary)
                .then_some(param),
            values: values(delta),
            commit,
        }
    }

    fn number(&self, param: &Float) -> f64 {
        self.values
            .iter()
            .find(|(name, _)| *name == param.name)
            .and_then(|(_, value)| value.as_f64())
            .unwrap_or(param.value)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Activity {
    pub(super) label: &'static str,
    pub(super) strength: f32,
}

pub(super) fn draw(
    ui: &mut Ui,
    block: &Block,
    palette: &Palette,
    activity: Activity,
    drag: &mut Option<Drag>,
) -> Interaction {
    if ui.available_width() < 36.0 {
        return Interaction::default();
    }
    match block.kind() {
        BlockKind::Osc => oscillator(ui, block, palette),
        BlockKind::Filter => filter(ui, block, palette, drag),
        BlockKind::Env => envelope(ui, block, palette, activity, drag),
        _ => Interaction::default(),
    }
}

fn oscillator(ui: &mut Ui, block: &Block, palette: &Palette) -> Interaction {
    let Some(wave) = block.value("wave") else {
        return Interaction::default();
    };
    let Some(choices) = block
        .kind()
        .spec()
        .params
        .iter()
        .find_map(|param| match param.ty {
            BlockParamType::Choice { values, .. } if param.name == "wave" => Some(values),
            _ => None,
        })
    else {
        return Interaction::default();
    };
    let wave = wave.as_str();
    let mut selected = None;
    ui.horizontal_wrapped(|ui| {
        for &choice in choices {
            if ui.selectable_label(wave == Some(choice), choice).clicked() {
                selected = Some(choice);
            }
        }
    });
    let response = canvas(ui, 46.0, Sense::click(), "Oscillator waveform", palette)
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Click to cycle waveforms");
    if response.clicked() {
        selected = choices
            .iter()
            .position(|&choice| Some(choice) == wave)
            .and_then(|index| choices.get(index + 1))
            .or_else(|| choices.first())
            .copied();
    }
    let plot = response.rect.shrink(8.0);
    ui.painter()
        .hline(plot.x_range(), plot.center().y, (1.0, palette.muted));
    let at = |x, y| {
        pos2(
            plot.lerp_inside(vec2(x, 0.0)).x,
            plot.center().y - plot.height() * y / 2.0,
        )
    };
    let points = match selected.or(wave) {
        Some("saw") => vec![at(0.0, -1.0), at(1.0, 1.0), at(1.0, -1.0)],
        Some("square") => vec![at(0.0, 1.0), at(0.5, 1.0), at(0.5, -1.0), at(1.0, -1.0)],
        Some("triangle") => vec![at(0.0, -1.0), at(0.5, 1.0), at(1.0, -1.0)],
        _ => (0_u8..=64)
            .map(|i| {
                let x = f32::from(i) / 64.0;
                at(x, (x * std::f32::consts::TAU).sin())
            })
            .collect(),
    };
    curve(ui, points, palette.accent());
    selected.map_or_else(Interaction::default, |choice| Interaction {
        select: Some("wave"),
        values: vec![("wave", Value::from(choice))],
        commit: true,
    })
}

fn filter(ui: &mut Ui, block: &Block, palette: &Palette, drag: &mut Option<Drag>) -> Interaction {
    let (cutoff, resonance) = (
        Float::read(block, "cutoff"),
        Float::read(block, "resonance"),
    );
    let mode = block.value("mode");
    let response = canvas(ui, 75.0, Sense::drag(), "Filter response", palette)
        .on_hover_cursor(CursorIcon::Move)
        .on_hover_text("Base response: drag sideways for cutoff, up/down for resonance");
    let plot = response.rect.shrink(8.0);
    let edit = Interaction::drag(&response, plot, drag, "cutoff", |delta| {
        vec![
            cutoff.shift(delta.x, true),
            resonance.shift(-delta.y, false),
        ]
    });
    let cutoff_hz = edit.number(&cutoff);
    let res = edit.number(&resonance);
    // The state-variable filter's base response, before sample-rate warping,
    // key tracking and cable modulation. Plot -36 through +24 dB.
    let damping = std::f64::consts::SQRT_2 - 1.31 * res;
    let point = |x: f32| {
        let ratio = cutoff.at(f64::from(x), true) / cutoff_hz;
        let numerator = match mode.as_ref().and_then(Value::as_str) {
            Some("highpass") => ratio * ratio,
            Some("bandpass") => ratio,
            _ => 1.0,
        };
        let gain = numerator / (1.0 - ratio * ratio).hypot(damping * ratio);
        let y = fraction((24.0 - 20.0 * gain.log10()) / 60.0);
        plot.lerp_inside(vec2(x, y))
    };
    let points = (0_u8..=96).map(|i| point(f32::from(i) / 96.0)).collect();
    let cutoff = point(fraction(cutoff.position(cutoff_hz, true)));
    ui.painter().hline(
        plot.x_range(),
        plot.lerp_inside(vec2(0.0, 0.4)).y,
        (1.0, palette.muted),
    );
    ui.painter()
        .vline(cutoff.x, plot.y_range(), (1.0, palette.muted));
    curve(ui, points, palette.accent());
    handle(
        ui,
        cutoff,
        palette,
        response.hovered() || response.dragged(),
    );
    edit
}

fn envelope(
    ui: &mut Ui,
    block: &Block,
    palette: &Palette,
    activity: Activity,
    drag: &mut Option<Drag>,
) -> Interaction {
    let params = ["attack", "decay", "sustain", "release"].map(|name| Float::read(block, name));
    let response = canvas(ui, 78.0, Sense::hover(), "ADSR envelope", palette);
    let plot = response.rect.shrink(8.0);
    let time_span = 0.15;
    let min_time_width = 0.09;
    // Give each log-scaled duration a minimum width for grabbing its handle.
    // Sustain time is set by the note, so the held segment has a fixed width.
    let points = |edit: &Interaction| {
        let width = |i: usize| {
            min_time_width + time_span * fraction(params[i].position(edit.number(&params[i]), true))
        };
        let attack = width(0);
        let decay = attack + width(1);
        let sustain = decay + 0.22;
        let release = sustain + width(3);
        let level = 1.0 - fraction(edit.number(&params[2]));
        [
            plot.lerp_inside(vec2(attack, 0.0)),
            plot.lerp_inside(vec2(decay, level)),
            plot.lerp_inside(vec2(sustain, level)),
            plot.lerp_inside(vec2(release, 1.0)),
        ]
    };
    let hit_size = vec2(18.0_f32.min(plot.width() * min_time_width), 18.0);
    let mut edit = Interaction::default();
    let mut hot = [false; 4];
    for (i, point) in points(&edit).into_iter().enumerate() {
        let param = params[i];
        let vertical = i == 2;
        let response = ui.interact(
            Rect::from_center_size(point, hit_size).intersect(response.rect),
            response.id.with(param.name),
            Sense::drag(),
        );
        let label = [
            "Attack handle",
            "Decay handle",
            "Sustain handle",
            "Release handle",
        ][i];
        label_graph(&response, label);
        let response = response
            .on_hover_cursor(if vertical {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::ResizeHorizontal
            })
            .on_hover_text(label);
        hot[i] = response.hovered() || response.dragged();
        let next = Interaction::drag(&response, plot, drag, param.name, |delta| {
            vec![param.shift(
                if vertical {
                    -delta.y
                } else {
                    delta.x / time_span
                },
                !vertical,
            )]
        });
        if !next.values.is_empty() {
            edit = next;
        }
    }
    let points = points(&edit);
    let colour = if activity.strength > 0.0 {
        palette.accent()
    } else {
        palette.foreground
    };
    ui.painter()
        .hline(plot.x_range(), plot.bottom(), (1.0, palette.muted));
    if activity.strength > 0.0 {
        ui.painter().hline(
            plot.left()..=plot.left() + plot.width() * activity.strength,
            response.rect.bottom() - 3.0,
            (2.0, colour),
        );
    }
    curve(
        ui,
        std::iter::once(plot.left_bottom()).chain(points).collect(),
        colour,
    );
    for (point, hot) in points.into_iter().zip(hot) {
        handle(ui, point, palette, hot);
    }
    edit
}

pub(super) fn canvas(
    ui: &mut Ui,
    height: f32,
    sense: Sense,
    label: &str,
    palette: &Palette,
) -> Response {
    let (_, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    if sense.senses_click() {
        response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), label));
    } else {
        label_graph(&response, label);
    }
    ui.painter().rect(
        response.rect,
        0,
        palette.dark_background,
        (1.0, palette.muted),
        StrokeKind::Inside,
    );
    response
}

fn label_graph(response: &Response, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::Image, response.enabled(), label));
}

fn curve(ui: &Ui, points: Vec<Pos2>, colour: egui::Color32) {
    ui.painter()
        .add(Shape::line(points, Stroke::new(1.5, colour)));
}

fn handle(ui: &Ui, point: Pos2, palette: &Palette, hot: bool) {
    ui.painter().rect(
        Rect::from_center_size(point, Vec2::splat(7.0)),
        0,
        if hot {
            palette.accent()
        } else {
            palette.dark_background
        },
        (1.0, palette.accent()),
        StrokeKind::Inside,
    );
}

#[derive(Clone, Copy)]
struct Float {
    name: &'static str,
    min: f64,
    max: f64,
    value: f64,
}

impl Float {
    fn read(block: &Block, name: &'static str) -> Self {
        let (min, max, default) = block
            .kind()
            .spec()
            .params
            .iter()
            .find_map(|param| match param.ty {
                BlockParamType::Float { min, max, default } if param.name == name => {
                    Some((min, max, default))
                }
                _ => None,
            })
            .expect("graph axes use catalog float parameters");
        let value = block
            .value(name)
            .and_then(|value| value.as_f64())
            .unwrap_or(default);
        Self {
            name,
            min,
            max,
            value,
        }
    }

    fn position(self, value: f64, log: bool) -> f64 {
        if log {
            (value / self.min).ln() / (self.max / self.min).ln()
        } else {
            (value - self.min) / (self.max - self.min)
        }
    }

    fn at(self, position: f64, log: bool) -> f64 {
        let position = position.clamp(0.0, 1.0);
        if log {
            self.min * (self.max / self.min).powf(position)
        } else {
            self.min + (self.max - self.min) * position
        }
    }

    fn shift(self, delta: f32, log: bool) -> (&'static str, Value) {
        let value = if delta == 0.0 {
            self.value
        } else {
            let next = self.at(self.position(self.value, log) + f64::from(delta), log);
            round_to_catalog_precision(next).clamp(self.min, self.max)
        };
        (self.name, Value::from(value))
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "egui plot positions are f32"
)]
pub(super) fn fraction(value: f64) -> f32 {
    value.clamp(0.0, 1.0) as f32
}
