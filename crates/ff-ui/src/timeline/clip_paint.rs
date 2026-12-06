use std::path::Path;

use egui::{
    Align2, Color32, FontId, Painter, Rect, emath::GuiRounding as _, pos2, text::LayoutJob,
};
use ff_core::{AudioClip, Clip, Note};
use ff_engine::media::Peaks;

use super::{clip_label, paint::PaintState, view::View};

pub(super) struct ClipPainter<'a> {
    painter: &'a Painter,
    font: &'a FontId,
    view: View,
    block: Rect,
    strip_bottom: f32,
    strips: [Color32; 2],
    bodies: [Color32; 2],
    label_colour: Color32,
    dimmed: bool,
    state: PaintState<'a>,
}

impl<'a> ClipPainter<'a> {
    pub(super) fn new(
        painter: &'a Painter,
        font: &'a FontId,
        view: View,
        block: Rect,
        colour: Color32,
        state: PaintState<'a>,
        dimmed: bool,
    ) -> Self {
        let palette = state.palette;
        let strip_height = painter
            .fonts_mut(|fonts| fonts.row_height(font))
            .round_to_pixels(painter.pixels_per_point());
        let fill = |colour| {
            if dimmed {
                palette.mix(colour, 0.35)
            } else {
                colour
            }
        };
        Self {
            painter,
            font,
            view,
            block,
            strip_bottom: block.top() + strip_height,
            strips: [colour, palette.mix(colour, 0.55)].map(fill),
            bodies: [palette.mix(colour, 0.28), palette.mix(colour, 0.16)].map(fill),
            label_colour: if dimmed {
                palette.muted
            } else {
                palette.on(colour)
            },
            dimmed,
            state,
        }
    }

    pub(super) fn draw(&self, clip: &Clip) {
        let audio = clip.audio();
        if let Some(audio) = audio
            && self
                .state
                .status
                .missing_audio
                .binary_search_by(|path| path.as_str().cmp(audio.file()))
                .is_ok()
        {
            self.draw_missing(clip);
            return;
        }
        let peaks = audio.and_then(|audio| self.state.handle.peaks(audio.file()));
        let sound = audio.map(|audio| Waveform {
            audio,
            peaks: peaks.as_deref(),
            seconds_per_beat: 60.0 / self.state.project.tempo(),
        });
        let notes = clip.notes();
        let mut preview = None;
        for (rect, start, first) in self.view.clip_passes(clip, self.block) {
            let (strip, body) = rect.split_top_bottom_at_y(self.strip_bottom.min(rect.bottom()));
            let pass = usize::from(!first);
            let ink = if self.dimmed {
                self.state.palette.muted
            } else {
                self.strips[pass]
            };
            self.painter.rect_filled(strip, 0, self.strips[pass]);
            if body.is_positive() {
                self.painter.rect_filled(body, 0, self.bodies[pass]);
                if let Some(sound) = &sound {
                    sound.draw(
                        &self.painter.with_clip_rect(body),
                        body,
                        self.view,
                        self.block.left(),
                        start,
                        ink,
                    );
                } else if body.width() >= 8.0 && !notes.is_empty() {
                    preview.get_or_insert_with(|| NotePreview::new(notes)).draw(
                        &self.painter.with_clip_rect(body),
                        body,
                        self.view,
                        self.block.left(),
                        start - clip.start().beats(),
                        ink,
                    );
                }
            }
            // Check for a full strip, not a galley height rounded on a different grid.
            if first && self.strip_bottom <= rect.bottom() && strip.width() > 8.0 {
                let title = audio.map_or_else(
                    || clip_label(clip),
                    |audio| {
                        let file = audio.file();
                        Path::new(file)
                            .file_stem()
                            .and_then(|stem| stem.to_str())
                            .unwrap_or(file)
                            .to_owned()
                    },
                );
                self.draw_title(strip, title);
            } else if !first {
                self.divider(self.painter, rect);
            }
        }
    }

    fn draw_title(&self, strip: Rect, title: String) {
        let mut job = LayoutJob::simple_singleline(title, self.font.clone(), self.label_colour);
        job.wrap.max_width = strip.width() - 8.0;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = self.painter.fonts_mut(|fonts| fonts.layout_job(job));
        let size = galley.size();
        if size.x <= strip.width() - 8.0
            && (!galley.elided || galley.rows.first().is_some_and(|row| row.glyphs.len() >= 4))
        {
            self.painter.with_clip_rect(strip).galley(
                pos2(strip.left() + 4.0, strip.center().y - size.y / 2.0),
                galley,
                self.label_colour,
            );
        }
    }

    fn divider(&self, painter: &Painter, rect: Rect) {
        if rect.left() > self.block.left() {
            painter.vline(
                rect.left(),
                rect.y_range(),
                (1.0, self.state.palette.background),
            );
        }
    }

    fn draw_missing(&self, clip: &Clip) {
        let ink = if self.dimmed {
            self.state.palette.muted
        } else {
            self.state.palette.red
        };
        for (index, (rect, _, first)) in self.view.clip_passes(clip, self.block).enumerate() {
            let painter = self.painter.with_clip_rect(rect);
            hatch(&painter, rect, ink);
            if index == 0 {
                painter.text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    "missing",
                    self.font.clone(),
                    ink,
                );
            } else if !first {
                self.divider(&painter, rect);
            }
        }
    }
}

struct NotePreview<'a> {
    notes: &'a [Note],
    middle: f32,
    range: f32,
}

impl<'a> NotePreview<'a> {
    fn new(notes: &'a [Note]) -> Self {
        let (low, high) = notes.iter().fold((u8::MAX, u8::MIN), |(low, high), note| {
            let pitch = note.pitch().midi();
            (low.min(pitch), high.max(pitch))
        });
        let (low, high) = (f32::from(low), f32::from(high));
        Self {
            notes: &notes[..notes.len().min(512)],
            middle: f32::midpoint(low, high),
            range: (high - low).max(12.0),
        }
    }

    fn draw(
        &self,
        painter: &Painter,
        body: Rect,
        view: View,
        origin: f32,
        offset: f64,
        ink: Color32,
    ) {
        let x = |beat| origin + view.x_of(beat + offset);
        let pitch_step = (body.height() - 4.0).max(0.0) / self.range;
        let stroke = ((body.height() / self.range).clamp(1.0, 3.0), ink);
        for note in self.notes {
            let start = x(note.start().beats());
            if start >= body.right() {
                break;
            }
            let end = x(note.end().beats());
            if end <= body.left() {
                continue;
            }
            let left = start.clamp(body.left(), body.right() - 1.0);
            let right = end.clamp(left + 1.0, body.right());
            let pitch = f32::from(note.pitch().midi());
            let y = (self.middle - pitch).mul_add(pitch_step, body.center().y);
            painter.hline(left..=right, y, stroke);
        }
    }
}

struct Waveform<'a> {
    audio: &'a AudioClip,
    peaks: Option<&'a Peaks>,
    seconds_per_beat: f64,
}

impl Waveform<'_> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "display scale fits f32 and bucket indices are clamped to the waveform"
    )]
    fn draw(
        &self,
        painter: &Painter,
        rect: Rect,
        view: View,
        origin: f32,
        start: f64,
        color: Color32,
    ) {
        let Some(peaks) = self.peaks else { return };
        let buckets_per_second = f64::from(peaks.rate) / peaks.per as f64;
        let bucket = |x| {
            ((view.beat_at(x - origin) - start) * self.seconds_per_beat + self.audio.offset())
                * buckets_per_second
        };
        let scale = 10.0_f64.powf(self.audio.gain_db() / 20.0) as f32 / 127.0;
        let y = |sample| {
            rect.center().y - (f32::from(sample) * scale).clamp(-1.0, 1.0) * rect.height() / 2.0
        };
        for column in 0..rect.width().ceil() as u32 {
            let x = rect.left() + column as f32;
            let next = (x + 1.0).min(rect.right());
            let from = bucket(x).floor() as usize;
            let to = (bucket(next).ceil() as usize).min(peaks.min_max.len());
            if from >= to {
                break;
            }
            let [min, max] = peaks.min_max[from..to]
                .iter()
                .fold([127, -127], |[lo, hi], &[min, max]| {
                    [lo.min(min), hi.max(max)]
                });
            painter.vline(f32::midpoint(x, next), y(max)..=y(min), (1.0, color));
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the positive viewport span determines the stripe count"
)]
fn hatch(painter: &Painter, rect: Rect, color: Color32) {
    painter.rect_filled(rect, 0, color.gamma_multiply(0.12));
    let span = rect.width() + rect.height();
    for stripe in 0..(span / 6.0).ceil() as u32 {
        let x = rect.left() - rect.height() + stripe as f32 * 6.0;
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            (1.0, color.gamma_multiply(0.4)),
        );
    }
}
