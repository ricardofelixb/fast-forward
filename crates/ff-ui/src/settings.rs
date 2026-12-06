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

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};
    use ff_engine::{
        Session,
        audio::{AudioOptions, AudioStatus},
    };

    use super::*;

    #[test]
    fn device_details_use_the_reported_values_and_do_not_guess_buffer_size() {
        let mut status = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .expect("start a device-free session")
        .status();
        status.audio_reason = None;
        status.audio = Some(AudioStatus {
            host: "ALSA".into(),
            device: "Studio interface".into(),
            rate: 48_000,
            buffer: Some(256),
            errors: 3,
        });
        let palette = Palette::default();
        let mut ui = Harness::builder().build_ui_state(
            move |ui, status| show(ui.ctx(), status, &palette, 8.0),
            status,
        );
        ui.run();
        for (label, value) in [
            ("Host", "ALSA"),
            ("Device", "Studio interface"),
            ("Sample rate", "48000 Hz"),
            ("Host buffer size", "256 frames"),
            ("Callback errors", "3"),
        ] {
            ui.get_by_label(label);
            ui.get_by_label(value);
        }

        let output = ui.state_mut().audio.as_mut().unwrap();
        output.buffer = None;
        output.errors = 4;
        ui.run();
        ui.get_by_label("Unknown");
        ui.get_by_label("4");
        assert!(ui.query_by_label("256 frames").is_none());
    }
}
