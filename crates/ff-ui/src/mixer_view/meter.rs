use egui::{Rect, Response, Sense, Ui, Vec2, pos2};
use ff_dsp::{MeterReading, StripLevel};

use crate::Palette;

pub(crate) struct StereoMeter([f32; 2]);

impl StereoMeter {
    pub(crate) fn new(level: Option<&StripLevel>) -> Self {
        Self(level.map_or([f32::NEG_INFINITY; 2], |level| {
            [level.left, level.right].map(|peak| 20.0 * peak.log10())
        }))
    }

    pub(crate) fn peak_label(&self) -> String {
        let peak = self.0[0].max(self.0[1]);
        if peak.is_finite() {
            format!("{peak:.1} dBFS")
        } else {
            "-inf".into()
        }
    }

    pub(crate) fn draw(
        &self,
        ui: &mut Ui,
        size: Vec2,
        vertical: bool,
        palette: &Palette,
    ) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let bands = if vertical {
            rect.split_left_right_at_x(rect.center().x)
        } else {
            rect.split_top_bottom_at_y(rect.center().y)
        };
        for (band, db) in <[Rect; 2]>::from(bands).into_iter().zip(self.0) {
            let band = band.shrink(1.0);
            ui.painter().rect_filled(band, 0, palette.selection);
            let fraction = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
            if fraction > 0.0 {
                let color = if db > -3.0 {
                    palette.red
                } else if db >= -12.0 {
                    palette.yellow
                } else {
                    palette.green
                };
                let fill = if vertical {
                    Rect::from_min_max(
                        pos2(band.left(), band.bottom() - fraction * band.height()),
                        band.max,
                    )
                } else {
                    band.with_max_x(band.left() + fraction * band.width())
                };
                ui.painter().rect_filled(fill, 0, color);
            }
        }
        response
    }
}

pub(crate) fn reduction(meters: &MeterReading) -> Option<f32> {
    (meters.reduction_db < -0.1).then_some(meters.reduction_db)
}
