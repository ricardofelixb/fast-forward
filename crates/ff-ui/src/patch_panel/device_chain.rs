//! Shared horizontal device surfaces for tracks, returns, and master.

use egui::{
    Align, Button, Frame, Id, Layout, Rect, Response, RichText, ScrollArea, Sense, Stroke, Ui,
    WidgetInfo, accesskit::Role, vec2,
};
use ff_dsp::{METER_FLOOR_DBFS, MeterFrame};

use super::effects::ChainControls;
use crate::{
    Palette,
    live_meters::{REPAINT_INTERVAL, dbfs},
    mixer_view::StereoMeter,
    theme::show_focus,
};

#[derive(Clone, Copy)]
pub(crate) struct Chain<'a> {
    height: f32,
    width: f32,
    palette: &'a Palette,
    meters: &'a MeterFrame,
    strip: &'a str,
}

impl<'a> Chain<'a> {
    pub(crate) fn show<R>(
        ui: &mut Ui,
        owner: (u64, &'a str),
        palette: &'a Palette,
        meters: &'a MeterFrame,
        draw: impl FnOnce(&mut Ui, Self) -> R,
    ) -> R {
        let height = (ui.available_height() - 12.0).max(1.0);
        let width = (ui.available_width() - 12.0).max(196.0);
        ScrollArea::horizontal()
            .id_salt(owner)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.push_id(owner, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw(
                            ui,
                            Self {
                                height,
                                width,
                                palette,
                                meters,
                                strip: owner.1,
                            },
                        )
                    })
                    .inner
                })
                .inner
            })
            .inner
    }

    pub(crate) fn card<S, A, B>(
        self,
        ui: &mut Ui,
        card: Card<'_>,
        state: &mut S,
        actions: impl FnOnce(&mut Ui, &mut S, bool) -> A,
        body: impl FnOnce(&mut Ui, &mut S) -> B,
    ) -> (Response, A, Option<B>) {
        let id = collapse_id(ui, card.id);
        let collapsed = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
        let ink = if card.bypassed {
            self.palette.dark_foreground
        } else {
            self.palette.foreground
        };
        let compact_width = 24.0;
        let expanded_width = card.width.min(self.width);
        let width = if collapsed {
            compact_width
        } else {
            expanded_width
        };
        let origin = ui.next_widget_position();
        let (toggle, action, content) = ui
            .push_id(card.id, |ui| {
                self.surface(ui, width, |ui| {
                    let caption = if collapsed {
                        "▸".into()
                    } else {
                        format!("▾ {}", card.title)
                    };
                    let verb = if collapsed { "Expand" } else { "Collapse" };
                    let header = if collapsed {
                        Layout::top_down(Align::Min)
                    } else {
                        Layout::left_to_right(Align::Center)
                    };
                    let (toggle, action) = ui
                        .allocate_ui_with_layout(vec2(width, 0.0), header, |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            let toggle = ui
                                .add(
                                    Button::new(RichText::new(caption).monospace().color(ink))
                                        .truncate(),
                                )
                                .accessible_name(format!("{verb} {}", card.title))
                                .on_hover_text(card.title);
                            (toggle, actions(ui, state, collapsed))
                        })
                        .inner;
                    if collapsed {
                        let galley = ui.painter().layout_no_wrap(
                            card.title.to_owned(),
                            egui::FontId::monospace(12.0),
                            ink,
                        );
                        let origin = egui::pos2(
                            toggle.rect.center().x + galley.size().y / 2.0,
                            ui.cursor().top() + 3.0,
                        );
                        let painter = ui.painter().with_clip_rect(ui.available_rect_before_wrap());
                        painter.add(
                            egui::epaint::TextShape::new(origin, galley, ink)
                                .with_angle(std::f32::consts::FRAC_PI_2),
                        );
                        (toggle, action, None)
                    } else {
                        ui.separator();
                        if card.bypassed {
                            ui.multiply_opacity(0.62);
                        }
                        let content = body(ui, state);
                        (toggle, action, Some(content))
                    }
                })
            })
            .inner;
        show_focus(ui, &toggle);
        if card.focus {
            toggle.request_focus();
        }
        if card.focus || toggle.gained_focus() || (toggle.clicked() && collapsed) {
            let width = if toggle.clicked() && collapsed {
                expanded_width
            } else {
                width
            };
            let rect = Rect::from_min_size(origin, vec2(width + 12.0, self.height));
            let clip = ui.clip_rect();
            if rect.left() < clip.left() || rect.right() > clip.right() {
                ui.scroll_to_rect_animation(
                    rect,
                    Some(Align::Min),
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        if toggle.clicked() {
            ui.data_mut(|data| data.insert_temp(id, !collapsed));
            ui.ctx().request_repaint();
        }
        (toggle, action, content)
    }

    pub(super) fn effect_body<R>(
        self,
        ui: &mut Ui,
        reduction: Option<(&str, bool, &str)>,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        ui.horizontal_top(|ui| {
            if let Some((id, on, title)) = reduction {
                self.reduction(ui, Some(id), on, title);
            }
            ui.vertical(|ui| {
                let height = ui.available_height();
                ScrollArea::vertical()
                    .min_scrolled_height(0.0)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // The scroll area otherwise offers infinite height to its contents.
                        ui.set_max_height(height);
                        body(ui)
                    })
                    .inner
            })
            .inner
        })
        .inner
    }

    pub(crate) fn meter(self, ui: &mut Ui, stage: Option<(&str, &str)>) {
        let (sample, label) = match stage {
            None => (
                self.meters.chain_input(self.strip),
                "Chain input meter".into(),
            ),
            Some((id, title)) => (
                self.meters.stage_level(self.strip, id),
                format!("{title} output meter"),
            ),
        };
        self.stereo(ui, sample, &label);
    }

    pub(super) fn limiter_output(self, ui: &mut Ui) {
        self.stereo(
            ui,
            self.meters.level(self.strip),
            "Master Limiter output meter",
        );
    }

    fn stereo(self, ui: &mut Ui, sample: [f32; 2], label: &str) {
        let meter = StereoMeter::new(sample, None);
        let response = meter.draw(ui, vec2(10.0, self.height), true, self.palette);
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, label));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(meter.peak_label()));
        if ui.is_rect_visible(response.rect)
            && sample.into_iter().any(|peak| dbfs(peak) > METER_FLOOR_DBFS)
        {
            ui.ctx().request_repaint_after(REPAINT_INTERVAL);
        }
    }

    pub(super) fn reduction(self, ui: &mut Ui, effect: Option<&str>, on: bool, title: &str) {
        let reading = on
            .then(|| match effect {
                Some(id) => self.meters.visible_stage_reduction(self.strip, id),
                None => self.meters.visible_reduction(),
            })
            .flatten();
        let (rect, response) =
            ui.allocate_exact_size(vec2(6.0, ui.available_height().max(1.0)), Sense::hover());
        ui.painter().rect_filled(rect, 0, self.palette.selection);
        if let Some(db) = reading {
            let height = rect.height() * (-db / 24.0).clamp(0.0, 1.0);
            ui.painter()
                .rect_filled(rect.with_max_y(rect.top() + height), 0, self.palette.yellow);
            if ui.is_rect_visible(rect) {
                ui.ctx().request_repaint_after(REPAINT_INTERVAL);
            }
        }
        let label = format!("{title} gain reduction");
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &label));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_value(format!("{:.1} dB", reading.unwrap_or(0.0)));
        });
        response.on_hover_text(label);
    }

    pub(crate) fn surface<R>(self, ui: &mut Ui, width: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
        ui.vertical(|ui| {
            Frame::new()
                .fill(self.palette.lighter_background)
                .stroke(Stroke::new(1.0, self.palette.selection))
                .inner_margin(5)
                .show(ui, |ui| {
                    ui.set_width(width.min(self.width));
                    ui.set_height((self.height - 12.0).max(1.0));
                    draw(ui)
                })
                .inner
        })
        .inner
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Card<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) width: f32,
    pub(crate) bypassed: bool,
    pub(crate) focus: bool,
}

pub(super) fn collapsed(ui: &Ui, id: &str) -> bool {
    ui.data(|data| data.get_temp(collapse_id(ui, id)).unwrap_or(false))
}

fn collapse_id(ui: &Ui, id: &str) -> Id {
    ui.make_persistent_id((id, "collapsed"))
}

pub(super) fn power(
    ui: &mut Ui,
    controls: &mut ChainControls,
    title: &str,
    on: bool,
    palette: &Palette,
) -> bool {
    let label = format!("{} {title}", if on { "Bypass" } else { "Enable" });
    let (dot, color) = if on {
        ("●", palette.green)
    } else {
        ("○", palette.dark_foreground)
    };
    let response = ui
        .button(RichText::new(dot).color(color))
        .accessible_name(&label)
        .on_hover_text(label);
    controls.control(ui, &response)
}

pub(super) fn remove(ui: &mut Ui, controls: &mut ChainControls, label: &str) -> bool {
    let response = ui.button("×").accessible_name(label).on_hover_text(label);
    controls.control(ui, &response)
}
