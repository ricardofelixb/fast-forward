use egui::{RichText, Role, Ui, WidgetInfo, vec2};
use ff_dsp::MeterReading;
use ff_engine::Status;

use crate::{
    Palette,
    mixer_view::{StereoMeter, reduction},
};

pub(crate) fn draw(ui: &mut Ui, status: &Status, meters: &MeterReading, palette: &Palette) {
    let t = &status.transport;
    ui.horizontal_centered(|ui| {
        if t.playing {
            ui.label(RichText::new("> PLAY").color(palette.green));
        } else {
            ui.label("[] STOP");
        }
        if status.recording {
            ui.label(RichText::new("REC").color(palette.red));
        }
        let bar = (t.position / 4.0).floor() + 1.0;
        let beat = t.position.rem_euclid(4.0).floor() + 1.0;
        ui.label(
            RichText::new(format!("{bar:.0}.{beat:.0}  {:.2} beats", t.position))
                .color(palette.accent()),
        );
        ui.label(format!("{:.1} BPM", t.tempo));
        if t.loop_region.on {
            ui.label(format!(
                "loop {:.2}–{:.2}",
                t.loop_region.start, t.loop_region.end
            ));
        }
        let click = if status.click { "on" } else { "off" };
        let armed = status.armed.as_deref().unwrap_or("–");
        ui.label(format!("click {click}  arm {armed}"));
        let missing = status.missing_audio.len();
        if missing > 0 {
            let files = if missing == 1 { "file" } else { "files" };
            ui.label(RichText::new(format!("missing audio: {missing} {files}")).color(palette.red));
        }
        StereoMeter::new(Some(&meters.master))
            .draw(ui, vec2(48.0, 10.0), false, palette)
            .widget_info(|| WidgetInfo::labeled(Role::Meter, true, "Master meter"));
        if let Some(db) = reduction(meters) {
            ui.label(RichText::new(format!("LIM {db:.1}")).color(palette.yellow));
        }
    });
}
