use egui::{Painter, Rect, Response, Sense, Ui, Vec2, pos2};
use ff_dsp::METER_FLOOR_DBFS;

use crate::{Palette, live_meters::dbfs};

pub(crate) struct StereoMeter([f32; 2]);

impl StereoMeter {
    pub(crate) fn new(level: [f32; 2]) -> Self {
        Self(level.map(dbfs))
    }

    pub(crate) fn peak_label(&self) -> String {
        let peak = self.0[0].max(self.0[1]);
        if peak > METER_FLOOR_DBFS {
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
        self.paint(ui.painter(), rect, vertical, palette, None);
        response
    }

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        vertical: bool,
        palette: &Palette,
        marks: Option<[f32; 2]>,
    ) {
        let bands = if vertical {
            rect.split_left_right_at_x(rect.center().x)
        } else {
            rect.split_top_bottom_at_y(rect.center().y)
        };
        for (channel, band) in <[Rect; 2]>::from(bands).into_iter().enumerate() {
            let band = band.shrink(1.0);
            let db = self.0[channel];
            painter.rect_filled(band, 0, palette.selection);
            let fraction = scale(db);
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
                painter.rect_filled(fill, 0, color);
            }
            if let Some(mark) = marks
                .map(|pair| pair[channel])
                .filter(|db| *db > METER_FLOOR_DBFS)
            {
                let y = (band.bottom() - scale(mark) * band.height()).min(band.bottom() - 1.0);
                painter.rect_filled(
                    band.with_min_y(y).with_max_y(y + 1.0),
                    0,
                    palette.foreground,
                );
            }
        }
    }
}

fn scale(db: f32) -> f32 {
    ((db - METER_FLOOR_DBFS) / -METER_FLOOR_DBFS).clamp(0.0, 1.0)
}
