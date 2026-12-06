use egui::{Painter, Rect, Response, Sense, Ui, Vec2};
use ff_dsp::METER_FLOOR_DBFS;

use crate::{Palette, live_meters::dbfs};

pub(crate) struct StereoMeter {
    levels: [f32; 2],
    peaks: [f32; 2],
    over: [bool; 2],
}

impl StereoMeter {
    pub(crate) fn new(sample: [f32; 2], peaks: Option<[f32; 2]>) -> Self {
        let levels = sample.map(dbfs);
        Self {
            levels,
            peaks: peaks.unwrap_or(levels),
            over: sample.map(|level| level > 1.0),
        }
    }

    pub(crate) fn peak_label(&self) -> String {
        let peak = self.levels[0].max(self.levels[1]);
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
        self.paint(ui.painter(), rect, vertical, palette);
        response
    }

    pub(crate) fn paint(&self, painter: &Painter, rect: Rect, vertical: bool, palette: &Palette) {
        let bands = if vertical {
            rect.split_left_right_at_x(rect.center().x)
        } else {
            rect.split_top_bottom_at_y(rect.center().y)
        };
        for (channel, band) in <[Rect; 2]>::from(bands).into_iter().enumerate() {
            let band = band.shrink(1.0);
            if !band.is_positive() {
                continue;
            }
            let length = if vertical {
                band.height()
            } else {
                band.width()
            };
            let db = self.levels[channel];
            painter.rect_filled(band, 0, palette.selection);
            let fill = scale(db) * length;
            if fill > 0.0 {
                let color = if db > -3.0 {
                    palette.red
                } else if db >= -12.0 {
                    palette.yellow
                } else {
                    palette.green
                };
                painter.rect_filled(band_range(band, vertical, 0.0, fill), 0, color);
            }
            let peak = self.peaks[channel];
            let (end, width, color) = if self.over[channel] {
                (length, 2.0, palette.red)
            } else if peak > METER_FLOOR_DBFS {
                (
                    (scale(peak) * length).max(1.0).min(length),
                    1.0,
                    palette.foreground,
                )
            } else {
                continue;
            };
            painter.rect_filled(
                band_range(band, vertical, (end - width).max(0.0), end),
                0,
                color,
            );
        }
    }
}

// Distances along the band run from silence to full scale in either orientation.
fn band_range(band: Rect, vertical: bool, start: f32, end: f32) -> Rect {
    if vertical {
        band.with_min_y(band.bottom() - end)
            .with_max_y(band.bottom() - start)
    } else {
        band.with_min_x(band.left() + start)
            .with_max_x(band.left() + end)
    }
}

fn scale(db: f32) -> f32 {
    ((db - METER_FLOOR_DBFS) / -METER_FLOOR_DBFS).clamp(0.0, 1.0)
}
