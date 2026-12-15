use egui::{
    Align, Align2, Color32, Label, Layout, PointerButton, Rect, Response, RichText, Role,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use ff_core::{Master, Project, Return, Track};

use crate::{
    Palette,
    keys::MixerKey,
    live_meters::{MeterView, paint_reduction},
    patch_panel::pill::paint_frame,
    piano_roll::outline,
};

mod controls;
mod meter;
mod pointer;
pub(crate) use controls::{Control, step_pan};
pub(crate) use meter::StereoMeter;
use meter::{Fader, paint_scale, peak_label};
use pointer::{Drag, MixerInput, PrimaryClick, pill_height};

const STRIP_CHARS: f32 = 12.0;

#[derive(Debug, Default)]
pub(crate) struct Mixer {
    row: usize,
    last_selected: Option<(String, usize)>,
    drag: Option<Drag>,
    last_click: Option<PrimaryClick>,
}

#[derive(Clone, Copy)]
pub(crate) enum Strip<'a> {
    Track(&'a Track),
    Return(&'a Return),
    Master(&'a Master),
}

impl<'a> Strip<'a> {
    pub(crate) fn id(self) -> &'a str {
        match self {
            Self::Track(track) => track.id(),
            Self::Return(ret) => ret.id(),
            Self::Master(_) => "master",
        }
    }

    fn volume(self) -> f64 {
        match self {
            Self::Track(track) => track.volume_db(),
            Self::Return(ret) => ret.volume_db(),
            Self::Master(master) => master.volume_db,
        }
    }

    fn last_row(self, project: &Project) -> usize {
        match self {
            Self::Track(_) => 1 + project.returns().len(),
            Self::Return(_) | Self::Master(_) => 1,
        }
    }

    fn secondary_control(self) -> Control<'static> {
        match self {
            Self::Master(_) => Control::Drive,
            _ => Control::Pan,
        }
    }

    fn pan(self) -> Option<f64> {
        match self {
            Self::Track(track) => Some(track.pan()),
            Self::Return(ret) => Some(ret.pan()),
            Self::Master(_) => None,
        }
    }
}

fn strips(project: &Project) -> impl Iterator<Item = Strip<'_>> + Clone {
    project
        .tracks()
        .iter()
        .map(|track| Strip::Track(track))
        .chain(project.returns().iter().map(|ret| Strip::Return(ret)))
        .chain([Strip::Master(project.master())])
}

impl Mixer {
    pub(crate) fn reset_controls(&mut self) {
        self.cancel_drag();
        self.last_click = None;
        self.row = 0;
    }

    fn selected(project: &Project, id: &str) -> usize {
        strips(project)
            .position(|strip| strip.id() == id)
            .unwrap_or(0)
    }

    pub(crate) fn adjacent<'a>(project: &'a Project, id: &str, delta: i8) -> Option<&'a str> {
        let next = Self::selected(project, id).checked_add_signed(isize::from(delta))?;
        Some(strips(project).nth(next)?.id())
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        meters: MeterView<'_>,
        palette: &Palette,
        char_width: f32,
        selection: (&str, bool),
    ) -> MixerInput {
        let (selected, focused) = selection;
        if !ui.is_enabled() {
            self.cancel_drag();
        }
        let mut input = MixerInput::default();
        ui.label("Mixer");
        let width = STRIP_CHARS * char_width;
        let index = Self::selected(project, selected);
        if let Some(strip) = strips(project).nth(index) {
            self.row = self.row.min(strip.last_row(project));
        }
        let reveal = self
            .last_selected
            .as_ref()
            .is_none_or(|(id, previous)| id != selected || *previous != index);
        if reveal {
            self.last_selected = Some((selected.to_owned(), index));
        }
        let master = project.tracks().len() + project.returns().len();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a project has far fewer than 16 million strips"
        )]
        let bank_width = master as f32 * width;
        let scroll = ui.spacing().scroll;
        let horizontal_gutter =
            scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
        // Leave the solid bank scrollbar room inside the drawer rather than growing the strips.
        let gutter = if bank_width + width > ui.available_width() {
            horizontal_gutter
        } else {
            0.0
        };
        let height = ui.available_height() - gutter - 1.0;
        let line = ui.text_style_height(&TextStyle::Monospace);
        let sends = f32::from(u16::try_from(project.returns().len().max(1)).unwrap_or(u16::MAX));
        let controls = (sends + 3.0) * (pill_height(ui) + 1.0);
        let meter_height = (height - line - pill_height(ui) - controls - 10.0).max(90.0);
        ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                let bank = ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let master_width = width.min(ui.available_width());
                    let viewport = ui.available_width() - master_width;
                    let mut paint = StripPaint {
                        project,
                        meters,
                        palette,
                        mixer: self,
                        input: &mut input,
                        height,
                        meter_height,
                        focused_row: None,
                    };
                    if viewport > 0.0 {
                        ScrollArea::horizontal()
                            .max_width(viewport)
                            .min_scrolled_width(0.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    for (i, strip) in strips(project).take(master).enumerate() {
                                        let is_selected = i == index;
                                        let rect = paint.draw(
                                            ui,
                                            strip,
                                            width,
                                            is_selected,
                                            focused && is_selected,
                                        );
                                        if reveal && is_selected {
                                            ui.scroll_to_rect(rect, None);
                                        }
                                    }
                                });
                            });
                    }
                    paint.draw(
                        ui,
                        Strip::Master(project.master()),
                        master_width,
                        index == master,
                        focused && index == master,
                    );
                    paint.focused_row
                });
                if let Some(row) = bank.inner
                    && (!ui.clip_rect().y_range().contains(row.top())
                        || !ui.clip_rect().y_range().contains(row.bottom()))
                {
                    ui.scroll_to_rect(row, None);
                }
            });
        if !input.control_clicked && ui.input(|i| i.pointer.primary_clicked()) {
            self.last_click = None;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.cancel_drag();
        }
        input
    }
}

struct StripPaint<'a> {
    project: &'a Project,
    meters: MeterView<'a>,
    palette: &'a Palette,
    mixer: &'a mut Mixer,
    input: &'a mut MixerInput,
    height: f32,
    meter_height: f32,
    focused_row: Option<Rect>,
}

impl StripPaint<'_> {
    fn draw(
        &mut self,
        ui: &mut Ui,
        strip: Strip<'_>,
        width: f32,
        is_selected: bool,
        has_focus: bool,
    ) -> Rect {
        let color = self.palette.track_colour(strip.id());
        let background = is_selected.then(|| ui.painter().add(Shape::Noop));
        let selected_row = self.mixer.row.min(strip.last_row(self.project));
        let pane =
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                ui.set_width(width);
                ui.set_min_height(self.height);
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                ui.add_space(5.0);
                let opacity = ui.opacity();
                let name = match strip {
                    Strip::Track(track) => {
                        if !self.project.audible(track) {
                            ui.multiply_opacity(0.5);
                        }
                        track.name()
                    }
                    Strip::Return(ret) => ret.name(),
                    Strip::Master(_) => "Output",
                };
                header(ui, width, strip.id(), name);
                let reduction = match strip {
                    Strip::Master(master) if master.limiter => self.meters.visible_reduction(),
                    _ => None,
                };
                let master = matches!(strip, Strip::Master(_));
                self.meter(ui, strip, width, is_selected || master, reduction);

                ui.spacing_mut().interact_size.y = pill_height(ui);
                ui.horizontal(|ui| {
                    ui.set_opacity(opacity);
                    ui.add_space(5.0);
                    self.flags(ui, strip);
                });
                ui.add_space(1.0);
                let row = self.values(ui, strip, selected_row);
                if let Some(db) = reduction {
                    ui.add(
                        Label::new(format!("{db:.1} dB"))
                            .truncate()
                            .selectable(false),
                    )
                    .on_hover_text("Limiter gain reduction");
                }
                row
            });
        let rect = pane.response.rect;
        if let Some(background) = background {
            ui.painter().set(
                background,
                Shape::rect_filled(rect, 0, self.palette.mix(color, 0.16)),
            );
        }
        if self.input.selected.is_none()
            && self.input.clear_peak.is_none()
            && ui.is_enabled()
            && pane.response.contains_pointer()
            && ui.input(|i| i.pointer.primary_clicked())
        {
            self.mixer.choose(strip, selected_row, self.input);
            self.input.inspect = true;
        }
        ui.painter()
            .vline(rect.right(), rect.y_range(), (1.0, self.palette.selection));
        if has_focus {
            outline(ui, rect, self.palette);
            outline(ui, pane.inner, self.palette);
            self.focused_row = Some(pane.inner);
        }
        let line = Rect::from_min_size(
            rect.min,
            vec2(rect.width(), if is_selected { 5.0 } else { 4.0 }),
        );
        ui.painter().rect_filled(line, 0, color);
        rect
    }

    fn values(&mut self, ui: &mut Ui, strip: Strip<'_>, selected_row: usize) -> Rect {
        let sends = self
            .project
            .returns()
            .iter()
            .filter(|_| matches!(strip, Strip::Track(_)))
            .map(|ret| Control::Send(ret));
        let controls = [Control::Volume, strip.secondary_control()]
            .into_iter()
            .chain(sends);
        let mut selected = Rect::NOTHING;
        for (row, control) in controls.enumerate() {
            let rect = self
                .mixer
                .control_row(ui, strip, row, control, self.input, self.palette);
            if row == selected_row {
                selected = rect;
            }
        }
        selected
    }

    fn peak_box(&mut self, ui: &mut Ui, strip: Strip<'_>, width: f32) {
        let (rect, response) = ui.allocate_exact_size(
            vec2((width - 10.0).max(0.0), pill_height(ui)),
            Sense::click(),
        );
        response.widget_info(|| {
            WidgetInfo::labeled(
                Role::Button,
                response.enabled(),
                format!("Clear peak hold for {}", strip.id()),
            )
        });
        let db = if response.clicked_by(PointerButton::Primary) {
            self.input.clear_peak = Some(strip.id().to_owned());
            ff_dsp::METER_FLOOR_DBFS
        } else {
            self.meters.held_peak(strip.id())
        };
        let color = if db > 0.0 {
            ui.painter().rect_filled(rect, 0, self.palette.red);
            self.palette.on(self.palette.red)
        } else {
            paint_frame(ui, &response, self.palette, false);
            self.palette.dark_foreground
        };
        ui.put(
            rect.shrink2(vec2(2.0, 1.0)),
            Label::new(RichText::new(peak_label(db)).color(color))
                .truncate()
                .halign(Align::Center)
                .selectable(false),
        );
        response.on_hover_text("Peak hold · click to clear");
    }

    fn meter(
        &mut self,
        ui: &mut Ui,
        strip: Strip<'_>,
        width: f32,
        numbers: bool,
        reduction: Option<f32>,
    ) {
        let meter = self.meters.stereo(strip.id());
        self.peak_box(ui, strip, width);
        ui.add_space(2.0);
        let (body, _) = ui.allocate_exact_size(vec2(width, self.meter_height), Sense::hover());
        let fader = Fader {
            rect: body
                .with_min_x(body.left() + width * 0.67)
                .with_max_x(body.right() - width * 0.10),
        };
        let stereo = Rect::from_min_max(
            pos2(body.left() + width * 0.16, body.top() + 4.0),
            pos2(body.left() + width * 0.39, body.bottom() - 4.0),
        );
        paint_scale(
            ui,
            stereo,
            &meter,
            &fader,
            numbers && width >= 75.0,
            self.palette,
        );
        let response = ui.interact(
            stereo,
            ui.make_persistent_id((strip.id(), "meter")),
            Sense::hover(),
        );
        response.widget_info(|| {
            WidgetInfo::labeled(
                Role::Image,
                response.enabled(),
                format!("Stereo meter {}", strip.id()),
            )
        });
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(meter.peak_label()));
        if matches!(strip, Strip::Master(_)) {
            let right = stereo.left() - width * 0.04;
            let gr = stereo
                .with_min_x(right - (width * 0.07).min(6.0))
                .with_max_x(right);
            paint_reduction(ui.painter(), gr, reduction, self.palette);
        }
        self.mixer
            .fader(ui, strip, &fader, self.input, self.palette);
        ui.add_space(3.0);
    }

    fn flags(&mut self, ui: &mut Ui, strip: Strip<'_>) {
        match strip {
            Strip::Track(track) => {
                self.flag(ui, strip, "M", track.muted(), MixerKey::Mute);
                self.flag(ui, strip, "S", track.soloed(), MixerKey::Solo);
            }
            Strip::Return(ret) => self.flag(ui, strip, "M", ret.muted(), MixerKey::Mute),
            Strip::Master(master) => self.flag(ui, strip, "LIM", master.limiter, MixerKey::Limiter),
        }
    }

    fn flag(&mut self, ui: &mut Ui, strip: Strip<'_>, label: &str, on: bool, key: MixerKey) {
        let (fill, chars) = match key {
            MixerKey::Mute => (self.palette.yellow, 2.0),
            MixerKey::Solo => (self.palette.green, 2.0),
            _ => (self.palette.accent(), 4.0),
        };
        let font = TextStyle::Monospace.resolve(ui.style());
        let width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
        let (_, response) =
            ui.allocate_exact_size(vec2(width * chars, pill_height(ui)), Sense::click());
        let clicked = flag_cell(
            ui,
            &response,
            label,
            label,
            on.then_some(fill),
            self.palette,
            Some(1.0),
        );
        if clicked {
            self.mixer.choose(
                strip,
                self.mixer.row.min(strip.last_row(self.project)),
                self.input,
            );
            self.input.commands.extend(strip.toggle(key));
        }
    }
}

pub(crate) fn flag_cell(
    ui: &Ui,
    response: &Response,
    letter: &str,
    label: &str,
    fill: Option<Color32>,
    palette: &Palette,
    sidebar_dim: Option<f32>,
) -> bool {
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, response.enabled(), fill.is_some(), label)
    });
    let rect = response.rect;
    let mut painter = ui.painter().with_clip_rect(rect);
    let color = if let Some(fill) = fill {
        painter.rect_filled(rect, 0, fill);
        palette.on(fill)
    } else if let Some(dim) = sidebar_dim {
        painter.multiply_opacity(dim);
        painter.rect_stroke(
            rect,
            0,
            Stroke::new(1.0, palette.dark_foreground.gamma_multiply(0.5)),
            StrokeKind::Inside,
        );
        palette.dark_foreground
    } else {
        palette.muted
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        TextStyle::Monospace.resolve(ui.style()),
        color,
    );
    response.clicked()
}

fn header(ui: &mut Ui, width: f32, id: &str, name: &str) {
    let line = ui.text_style_height(&TextStyle::Monospace);
    let (rect, _) = ui.allocate_exact_size(vec2(width, line), Sense::hover());
    let mut font = TextStyle::Monospace.resolve(ui.style());
    font.size *= if id == "master" { 0.84 } else { 0.9 };
    let char_width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let id_width = f32::from(u16::try_from(id.len()).unwrap_or(u16::MAX)) * char_width + 1.0;
    let inner = rect.shrink2(vec2(4.0, 0.0));
    let (id_rect, name_rect) =
        inner.split_left_right_at_x((inner.left() + id_width).min(inner.right()));
    let id = RichText::new(id).font(font.clone()).strong();
    let name = RichText::new(name).font(font);
    ui.put(id_rect, Label::new(id).truncate().selectable(false));
    ui.put(
        name_rect.with_min_x(name_rect.left() + 2.0),
        Label::new(name).truncate().selectable(false),
    );
}

pub(crate) fn zero_rounded_db(db: f64) -> f64 {
    if (db * 10.0).round() == 0.0 { 0.0 } else { db }
}

pub(crate) fn pan_label(pan: f64) -> String {
    let percent = (pan.abs() * 100.0).round();
    if percent == 0.0 {
        return "C".into();
    }
    let side = if pan.is_sign_negative() { 'L' } else { 'R' };
    format!("{percent:.0}{side}")
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};
    use ff_dsp::MeterFrame;

    use super::*;

    fn meter_frame() -> MeterFrame {
        let mut frame = MeterFrame::default();
        frame.set_levels(
            [("t1", [10.0_f32.powf(-6.0 / 20.0), 0.0])],
            [0.1, 1.0],
            -2.4,
        );
        frame
    }

    #[test]
    fn paints_stereo_peaks_and_limiter_reduction_from_a_stub_reading() {
        let palette = Palette::default();
        let meters = meter_frame();
        let mut project = ff_core::Document::new(Project::new("Mixer"));
        let command = ff_core::Command::parse_text("track add", &["Lead"]).unwrap();
        project.execute(command).unwrap();
        let project = project.project();
        let mut mixer = Mixer::default();
        let ui = Harness::new_ui(|ui| {
            mixer.draw(
                ui,
                project,
                MeterView::from_frame(&meters),
                &palette,
                8.0,
                ("t1", true),
            );
        });
        ui.get_by_label("-6.0 dBFS");
        ui.get_by_label("-2.4 dB");
        for color in [palette.green, palette.yellow, palette.red] {
            assert_eq!(
                ui.output()
                    .shapes
                    .iter()
                    .filter(|item| {
                        matches!(&item.shape, Shape::Rect(rect) if rect.fill == color && rect.rect.height() > 20.0 && rect.rect.width() > 6.0)
                    })
                    .count(),
                1
            );
        }
    }
}
