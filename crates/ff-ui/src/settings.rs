use egui::{Context, Frame, Id, Modal, RichText, Stroke};
use ff_engine::Status;

use crate::Palette;

pub(crate) fn show(ctx: &Context, status: &Status, palette: &Palette, char_width: f32) {
    let frame = Frame::new()
        .fill(palette.background)
        .stroke(Stroke::new(1.0, palette.muted))
        .inner_margin(12);
    let id = Id::unique("settings");
    let width = (44.0 * char_width).min(ctx.content_rect().width());
    let inner_width = (width - frame.total_margin().sum().x).max(0.0);
    Modal::new(id)
        .area(Modal::default_area(id).default_width(width).fade_in(false))
        .frame(frame)
        .backdrop_color(egui::Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.set_width(inner_width);
            ui.label(RichText::new("Settings").strong());
            ui.separator();
            ui.label(RichText::new("Audio output").color(palette.accent()));
            if status.audio.is_none() {
                let silent = status
                    .audio_reason
                    .as_deref()
                    .map_or_else(|| "Silent".into(), |reason| format!("Silent: {reason}"));
                ui.label(silent);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Esc close").color(palette.dark_foreground));
        });
}
