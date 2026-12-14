//! Shared horizontal device surfaces for tracks, returns, and master.

use egui::{Button, Frame, Id, Response, RichText, ScrollArea, Stroke, Ui};

use super::effects::ChainControls;
use crate::{Palette, theme::show_focus};

#[derive(Clone, Copy)]
pub(crate) struct Chain<'a> {
    height: f32,
    palette: &'a Palette,
}

impl<'a> Chain<'a> {
    pub(crate) fn show<R>(
        ui: &mut Ui,
        owner: (u64, &str),
        palette: &'a Palette,
        draw: impl FnOnce(&mut Ui, Self) -> R,
    ) -> R {
        let height = (ui.available_height() - 12.0).max(1.0);
        ScrollArea::horizontal()
            .id_salt(owner)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.push_id(owner, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        draw(ui, Self { height, palette })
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
        actions: impl FnOnce(&mut Ui, &mut S) -> A,
        body: impl FnOnce(&mut Ui, &mut S) -> B,
    ) -> (Response, Option<A>, Option<B>) {
        let id = collapse_id(ui, card.id);
        let collapsed = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
        let ink = if card.bypassed {
            self.palette.dark_foreground
        } else {
            self.palette.foreground
        };
        let (toggle, action, content) = ui
            .push_id(card.id, |ui| {
                self.surface(ui, if collapsed { 24.0 } else { card.width }, |ui| {
                    if collapsed {
                        let toggle = ui
                            .button(RichText::new("▸").monospace().color(ink))
                            .accessible_name(format!("Expand {}", card.title))
                            .on_hover_text(card.title);
                        let galley = ui.painter().layout_no_wrap(
                            card.title.to_owned(),
                            egui::FontId::monospace(12.0),
                            ink,
                        );
                        let origin = egui::pos2(
                            toggle.rect.center().x + galley.size().y / 2.0,
                            toggle.rect.bottom() + 6.0,
                        );
                        let painter = ui.painter().with_clip_rect(ui.available_rect_before_wrap());
                        painter.add(
                            egui::epaint::TextShape::new(origin, galley, ink)
                                .with_angle(std::f32::consts::FRAC_PI_2),
                        );
                        (toggle, None, None)
                    } else {
                        let (toggle, action) = ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                let toggle = ui
                                    .add(
                                        Button::new(
                                            RichText::new(format!("▾ {}", card.title))
                                                .monospace()
                                                .color(ink),
                                        )
                                        .truncate(),
                                    )
                                    .accessible_name(format!("Collapse {}", card.title));
                                (toggle, actions(ui, state))
                            })
                            .inner;
                        ui.separator();
                        if card.bypassed {
                            ui.multiply_opacity(0.62);
                        }
                        let content = body(ui, state);
                        (toggle, Some(action), Some(content))
                    }
                })
            })
            .inner;
        show_focus(ui, &toggle);
        if toggle.clicked() {
            ui.data_mut(|data| data.insert_temp(id, !collapsed));
            ui.ctx().request_repaint();
        }
        (toggle, action, content)
    }

    pub(crate) fn surface<R>(self, ui: &mut Ui, width: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
        ui.vertical(|ui| {
            Frame::new()
                .fill(self.palette.lighter_background)
                .stroke(Stroke::new(1.0, self.palette.selection))
                .inner_margin(5)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_height((self.height - 12.0).max(1.0));
                    draw(ui)
                })
                .inner
        })
        .inner
    }
}

pub(crate) struct Card<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) width: f32,
    pub(crate) bypassed: bool,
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
