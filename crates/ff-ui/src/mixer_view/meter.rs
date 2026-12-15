use egui::{
    Align2, FontId, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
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
        peak_label(self.levels[0].max(self.levels[1]))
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
        self.paint_scaled(painter, rect, vertical, palette, scale);
    }

    fn paint_scaled(
        &self,
        painter: &Painter,
        rect: Rect,
        vertical: bool,
        palette: &Palette,
        scale: fn(f32) -> f32,
    ) {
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

pub(super) fn peak_label(peak: f32) -> String {
    if peak > METER_FLOOR_DBFS {
        let peak = super::zero_rounded_db(f64::from(peak));
        format!("{peak:.1} dBFS")
    } else {
        "-inf".into()
    }
}

const HEADROOM: f32 = 6.0;
const SPAN: f32 = HEADROOM - METER_FLOOR_DBFS;
const CAP: f32 = 7.0;

pub(super) struct Fader {
    pub(super) rect: Rect,
}

impl Fader {
    fn travel(&self) -> Rect {
        self.rect.shrink2(vec2(0.0, 4.0))
    }

    fn y(&self, db: f32) -> f32 {
        self.travel().bottom() - mixer_scale(db) * self.travel().height()
    }

    pub(super) fn at(&self, y: f32) -> f64 {
        let t = ((self.travel().bottom() - y) / self.travel().height()).clamp(0.0, 1.0);
        f64::from(SPAN * t + METER_FLOOR_DBFS)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "fader values fit in the paint coordinate precision"
    )]
    pub(super) fn thumb(&self, db: f64) -> Rect {
        Rect::from_center_size(
            pos2(self.rect.center().x, self.y(db as f32)),
            vec2(self.rect.width() - 2.0, CAP),
        )
    }

    pub(super) fn dragged(&self, start: f64, origin: f32, y: f32, fine: bool) -> f64 {
        if fine || (origin - self.thumb(start).center().y).abs() <= CAP * 0.5 {
            let delta = f64::from((origin - y) * SPAN / self.travel().height());
            (start + delta * if fine { 0.1 } else { 1.0 })
                .clamp(*ff_core::VOLUME.start(), *ff_core::VOLUME.end())
        } else {
            self.at(y)
        }
    }

    pub(super) fn paint(&self, ui: &Ui, value: f64, active: bool, palette: &Palette) {
        let thumb = self.thumb(value);
        let travel = self.travel();
        let rail = Rect::from_center_size(self.rect.center(), vec2(3.0, travel.height()));
        let painter = ui.painter();
        painter.rect_filled(rail, 0, palette.muted);
        painter.rect(
            thumb,
            0,
            if active {
                palette.accent()
            } else {
                palette.foreground
            },
            Stroke::new(1.0, palette.dark_background),
            StrokeKind::Inside,
        );
        painter.hline(
            thumb.x_range().shrink(3.0),
            thumb.center().y,
            (1.0, palette.dark_background),
        );
    }
}

pub(super) fn paint_scale(
    ui: &Ui,
    rect: Rect,
    meter: &StereoMeter,
    fader: &Fader,
    numbers: bool,
    palette: &Palette,
) {
    // The meter painter shrinks each band by a pixel. Match its inner edge to the fader travel.
    meter.paint_scaled(
        ui.painter(),
        rect.expand2(vec2(0.0, 1.0)),
        true,
        palette,
        mixer_scale,
    );
    let font = FontId::monospace(if rect.height() < 100.0 { 8.0 } else { 9.0 });
    for (db, label) in [
        (6.0, "+6"),
        (0.0, "0"),
        (-6.0, "-6"),
        (-12.0, "-12"),
        (-18.0, "-18"),
        (-24.0, "-24"),
        (-36.0, "-36"),
        (-60.0, "-60"),
    ] {
        let y = fader.y(db);
        let x = rect.right() + 2.0;
        let unity = db == 0.0;
        let color = if unity {
            palette.foreground
        } else {
            palette.dark_foreground
        };
        ui.painter()
            .hline(x..=(x + if unity { 5.0 } else { 3.0 }), y, (1.0, color));
        if numbers {
            ui.painter().text(
                pos2(x + 7.0, y),
                Align2::LEFT_CENTER,
                label,
                font.clone(),
                color,
            );
        }
    }
}

fn mixer_scale(db: f32) -> f32 {
    ((db - METER_FLOOR_DBFS) / SPAN).clamp(0.0, 1.0)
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
