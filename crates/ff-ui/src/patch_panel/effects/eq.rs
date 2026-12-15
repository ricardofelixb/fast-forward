use egui::{Align, Align2, Button, CursorIcon, FontId, Layout, Rect, Sense, Shape, Ui, pos2, vec2};
use ff_core::{Command, EQ_BAND_COUNT, EqBand, EqBandKind, EqShape};
use ff_dsp::{SAMPLE_RATE, eq::EqSettings};

use super::{EffectsPanel, PillEdit, bounds, changed, effect_spec};
use crate::{
    Palette,
    patch_panel::{
        Edit,
        graphs::{Drag, canvas, fraction},
        pill::PillScale,
    },
    settings::choice,
};

type Bands = [EqBand; EQ_BAND_COUNT as usize];
const MIN_PLOT_HEIGHT: f32 = 116.0;
const FLAT_FREQUENCIES: [f64; EQ_BAND_COUNT as usize] = [
    80.0, 160.0, 320.0, 640.0, 1_280.0, 2_560.0, 5_120.0, 10_000.0,
];
const SHAPES: [(EqShape, &str); 5] = [
    (EqShape::LowShelf, "Low shelf"),
    (EqShape::Peak, "Peak"),
    (EqShape::HighShelf, "High shelf"),
    (EqShape::HighPass, "High-pass"),
    (EqShape::LowPass, "Low-pass"),
];

impl EffectsPanel {
    pub(super) fn eq(
        &mut self,
        ui: &mut Ui,
        track: &str,
        insert: &str,
        palette: &Palette,
        bands: &Bands,
        generation: u64,
    ) -> Option<Edit> {
        let spec = effect_spec("track insert eq");
        let wide = ui.available_width() >= 340.0;
        if wide {
            let total_w = ui.available_width();
            let right_w = (total_w * 0.46).clamp(156.0, 200.0);
            let left_w = total_w - right_w - 8.0;
            let height = ui.available_height().max(MIN_PLOT_HEIGHT);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let graph = ui
                    .allocate_ui_with_layout(
                        vec2(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            self.plot(ui, height, palette, insert, bands)
                        },
                    )
                    .inner;
                ui.allocate_ui_with_layout(vec2(right_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(right_w);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    self.band_tabs(ui, bands);
                    self.eq_controls(ui, spec, track, insert, palette, bands, graph, generation)
                })
                .inner
            })
            .inner
        } else {
            let graph = self.plot(ui, MIN_PLOT_HEIGHT, palette, insert, bands);
            self.band_tabs(ui, bands);
            self.eq_controls(ui, spec, track, insert, palette, bands, graph, generation)
        }
    }

    fn band_tabs(&mut self, ui: &mut Ui, bands: &Bands) {
        let count = f32::from(EQ_BAND_COUNT);
        let gap = 2.0;
        let width = ((ui.available_width() - (count - 1.0) * gap) / count).clamp(17.0, 23.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.spacing_mut().button_padding.x = 3.0;
            for i in 0..bands.len() {
                let number = i + 1;
                let response = ui
                    .add(
                        Button::selectable(i == self.band, number.to_string())
                            .min_size(vec2(width, 0.0)),
                    )
                    .accessible_name(format!("Band {number}"));
                if self.controls.control(ui, &response) && self.band != i {
                    self.band = i;
                    self.cancel_gesture();
                    self.controls.dropdown.dismiss(ui.ctx());
                }
            }
        });
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "EQ band controls combine band state, graph preview, spec, and session generation"
    )]
    fn eq_controls(
        &mut self,
        ui: &mut Ui,
        spec: &ff_core::CommandSpec,
        track: &str,
        insert: &str,
        palette: &Palette,
        bands: &Bands,
        graph: Option<(EqBand, bool)>,
        generation: u64,
    ) -> Option<Edit> {
        let stored = bands[self.band];
        let preview = graph.map_or(stored, |(band, _)| band);
        let current = stored.kind.shape();
        let (_, label) = SHAPES.into_iter().find(|(shape, _)| *shape == current)?;
        let band_num = u8::try_from(self.band + 1).expect("EQ has eight bands");
        let default_freq = FLAT_FREQUENCIES[self.band];
        ui.push_id(self.band, |ui| {
            let shape = self.controls.pick(ui, "Band shape", label, |ui, opening| {
                SHAPES.into_iter().find_map(|(shape, label)| {
                    let selected = shape == current;
                    (choice(ui, selected, label, opening && selected) && !selected).then_some(shape)
                })
            });
            let mut prompt_edit: Option<Edit> = None;
            let mut freq_edit = self.eq_pill(
                ui,
                spec,
                (track, insert, band_num, generation),
                ("frequency-hz", "Frequency"),
                (preview.frequency_hz, stored.frequency_hz, default_freq),
                PillScale::log(220.0, 1.0, 0.1),
                palette,
                &mut prompt_edit,
            );
            let mut gain_edit = (!current.is_pass())
                .then(|| {
                    self.eq_pill(
                        ui,
                        spec,
                        (track, insert, band_num, generation),
                        ("gain-db", "Gain"),
                        (preview.gain_db, stored.gain_db, 0.0),
                        PillScale::linear(0.5, 0.1),
                        palette,
                        &mut prompt_edit,
                    )
                })
                .flatten();
            let q = match stored.kind {
                EqBandKind::Peak { q } => self.eq_pill(
                    ui,
                    spec,
                    (track, insert, band_num, generation),
                    ("q", "Q"),
                    (q, q, 1.0),
                    PillScale::log(180.0, 0.05, 0.01),
                    palette,
                    &mut prompt_edit,
                ),
                _ => None,
            };
            let slope_db = stored.kind.slope().and_then(|current| {
                self.controls.pick(
                    ui,
                    "Band slope",
                    &format!("{current} dB/oct"),
                    |ui, opening| {
                        EqBandKind::SLOPES_DB.into_iter().find(|&slope| {
                            let selected = slope == current;
                            let label = format!("{slope} dB/oct");
                            choice(ui, selected, &label, opening && selected) && !selected
                        })
                    },
                )
            });
            if let Some((band, true)) = graph {
                freq_edit = changed(stored.frequency_hz, band.frequency_hz);
                gain_edit = changed(stored.gain_db, band.gain_db);
            }
            let commit = (shape.is_some()
                || slope_db.is_some()
                || [freq_edit, gain_edit, q].iter().any(Option::is_some))
            .then(|| {
                Edit::Insert(
                    Command::InsertEq {
                        track: track.to_owned(),
                        insert: insert.to_owned(),
                        band: band_num,
                        shape,
                        frequency_hz: freq_edit,
                        gain_db: gain_edit,
                        q,
                        slope_db,
                    },
                    generation,
                )
            });
            commit.or(prompt_edit)
        })
        .inner
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared EQ parameter pill helper handles prompt capture and default reset command"
    )]
    fn eq_pill(
        &mut self,
        ui: &mut Ui,
        spec: &ff_core::CommandSpec,
        target: (&str, &str, u8, u64),
        names: (&str, &str),
        values: (f64, f64, f64),
        scale: PillScale,
        palette: &Palette,
        prompt_edit: &mut Option<Edit>,
    ) -> Option<f64> {
        let (track, insert, band, generation) = target;
        let (name, label) = names;
        let (shown, stored, default) = values;
        let reset = changed(stored, default).map(|val| Command::InsertEq {
            track: track.to_owned(),
            insert: insert.to_owned(),
            band,
            shape: None,
            frequency_hz: (name == "frequency-hz").then_some(val),
            gain_db: (name == "gain-db").then_some(val),
            q: (name == "q").then_some(val),
            slope_db: None,
        });
        match self.pill(
            ui,
            spec,
            name,
            label,
            shown,
            scale,
            palette,
            format!("track insert eq {track} {insert} {band} --{name}"),
            reset,
            generation,
        ) {
            PillEdit::Value(v) => Some(v),
            PillEdit::Prompt(edit) => {
                if prompt_edit.is_none() {
                    *prompt_edit = Some(*edit);
                }
                None
            }
            PillEdit::None => None,
        }
    }

    fn plot(
        &mut self,
        ui: &mut Ui,
        height: f32,
        palette: &Palette,
        insert: &str,
        bands: &Bands,
    ) -> Option<(EqBand, bool)> {
        let spec = effect_spec("track insert eq");
        let (hz, _) = bounds(spec, "frequency-hz");
        let (db, _) = bounds(spec, "gain-db");
        let graph = canvas(
            ui,
            height,
            Sense::hover(),
            "EQ band frequencies and gains",
            palette,
        );
        let plot = Rect::from_min_max(
            graph.rect.min + vec2(32.0, 12.0),
            graph.rect.max - vec2(16.0, 19.0),
        );
        let scale = (hz.end() / hz.start()).ln();
        let span = db.end() - db.start();
        let x = |f: f64| (f / hz.start()).ln() / scale;
        let y = |g: f64| (db.end() - g) / span;
        let point = |f, g| plot.lerp_inside(vec2(fraction(x(f)), fraction(y(g))));
        let marker = |band: EqBand, settings: &EqSettings| {
            let gain = if band.kind.shape().is_pass() {
                settings.response_db(band.frequency_hz)
            } else {
                band.gain_db
            };
            point(band.frequency_hz, gain)
        };
        let settings = |bands: Bands| {
            EqSettings::new(SAMPLE_RATE, bands.map(Into::into)).expect("valid project EQ bands")
        };
        let stored = settings(*bands);
        let mut preview = *bands;
        let mut edit = None;
        let mut hovered = [false; EQ_BAND_COUNT as usize];
        let selected = self.band;
        // Put the selected marker on top when two bands are at the same position.
        let order = || {
            (0..bands.len())
                .filter(|i| *i != selected)
                .chain([selected])
        };
        for i in order() {
            let mut band = bands[i];
            let hit = Rect::from_center_size(marker(band, &stored), vec2(22.0, 22.0))
                .intersect(graph.rect);
            let response = ui
                .interact(hit, graph.id.with(i), Sense::click_and_drag())
                .accessible_name(format!("Band {} point", i + 1))
                .on_hover_cursor(CursorIcon::Grab);
            if self.controls.control(ui, &response) {
                self.band = i;
            }
            if let Some((delta, done)) = Drag::update(&mut self.graph_drag, &response, plot) {
                self.band = i;
                if delta.x != 0.0 {
                    band.frequency_hz = (hz.start()
                        * (scale * (x(band.frequency_hz) + f64::from(delta.x)).clamp(0.0, 1.0))
                            .exp())
                    .round()
                    .clamp(*hz.start(), *hz.end());
                }
                if delta.y != 0.0 && !band.kind.shape().is_pass() {
                    let gain = ((band.gain_db - f64::from(delta.y) * span) * 10.0).round() / 10.0;
                    band.gain_db = gain.clamp(*db.start(), *db.end());
                }
                preview[i] = band;
                edit = Some((band, done));
            }
            hovered[i] = response.hovered();
        }
        let response = if edit.is_some() {
            settings(preview)
        } else {
            stored
        };
        self.spectrum.draw(ui, &graph, plot, palette, insert, x);
        grid(ui, palette, plot, point);
        let curve = (0..128)
            .map(|i| {
                let hz = hz.start() * (scale * f64::from(i) / 127.0).exp();
                point(hz, response.response_db(hz))
            })
            .collect();
        ui.painter()
            .add(Shape::line(curve, (2.0, palette.accent())));
        for i in order() {
            draw_marker(
                ui,
                palette,
                marker(preview[i], &response),
                i,
                i == self.band || hovered[i],
            );
        }
        edit
    }
}

fn draw_marker(ui: &Ui, palette: &Palette, point: egui::Pos2, index: usize, active: bool) {
    let (fill, ink) = if active {
        (palette.accent(), palette.dark_background)
    } else {
        (palette.dark_background, palette.foreground)
    };
    ui.painter()
        .circle(point, 8.0, fill, (1.0, palette.accent()));
    ui.painter().text(
        point,
        Align2::CENTER_CENTER,
        (index + 1).to_string(),
        FontId::monospace(10.0),
        ink,
    );
}

fn grid(ui: &Ui, palette: &Palette, plot: Rect, point: impl Fn(f64, f64) -> egui::Pos2) {
    let paint = ui.painter();
    let text = |pos, align, label| {
        paint.text(
            pos,
            align,
            label,
            FontId::monospace(10.0),
            palette.dark_foreground,
        )
    };
    for (gain, label) in [(24.0, "+24"), (0.0, "0 dB"), (-24.0, "−24")] {
        let y = point(20.0, gain).y;
        let color = if gain == 0.0 {
            palette.dark_foreground
        } else {
            palette.muted
        };
        paint.hline(plot.x_range(), y, (1.0, color));
        text(pos2(plot.left() - 4.0, y), Align2::RIGHT_CENTER, label);
    }
    for (hz, label) in [
        (20.0, "20"),
        (100.0, "100"),
        (1000.0, "1k"),
        (20000.0, "20k"),
    ] {
        let x = point(hz, 0.0).x;
        paint.vline(x, plot.y_range(), (1.0, palette.muted));
        text(pos2(x, plot.bottom() + 7.0), Align2::CENTER_CENTER, label);
    }
}
