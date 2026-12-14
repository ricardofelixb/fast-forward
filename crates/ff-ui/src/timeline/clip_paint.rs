use std::path::Path;

use egui::{
    Align2, Color32, FontId, Painter, Rect, Shape, TextStyle, Ui, emath::GuiRounding as _, lerp,
    pos2, text::LayoutJob,
};
use ff_core::{Clip, FadeCurve, Note, Track, shift_label};
use ff_dsp::fade_gain;

use super::{
    audio::{FadeEdit, Waveform},
    clip_label,
    paint::PaintState,
    view::{FadeSide, View},
};

#[derive(Clone, Copy)]
pub(super) enum ClipStyle {
    Normal,
    Automation,
    Muted,
}

impl ClipStyle {
    /// Automation mode dims every clip alike, so a muted clip only stands out outside it.
    pub(super) const fn new(automation: bool, muted: bool) -> Self {
        match (automation, muted) {
            (true, _) => Self::Automation,
            (false, true) => Self::Muted,
            (false, false) => Self::Normal,
        }
    }
}

pub(super) struct ClipPainter<'a> {
    painter: &'a Painter,
    font: &'a FontId,
    view: View,
    block: Rect,
    strip_bottom: f32,
    strips: [Color32; 2],
    bodies: [Color32; 2],
    label_colour: Color32,
    style: ClipStyle,
    state: PaintState<'a>,
}

pub(crate) fn strip_height(ui: &Ui) -> f32 {
    let font = TextStyle::Monospace.resolve(ui.style());
    ui.fonts_mut(|fonts| fonts.row_height(&font))
        .round_to_pixels(ui.pixels_per_point())
}

impl<'a> ClipPainter<'a> {
    #[expect(
        clippy::too_many_arguments,
        reason = "shared per-lane paint context and strip height"
    )]
    pub(super) fn new(
        painter: &'a Painter,
        font: &'a FontId,
        view: View,
        block: Rect,
        strip_height: f32,
        colour: Color32,
        state: PaintState<'a>,
        style: ClipStyle,
    ) -> Self {
        let palette = state.palette;
        let fill = |colour| match style {
            ClipStyle::Normal => colour,
            ClipStyle::Automation | ClipStyle::Muted => palette.mix(colour, 0.35),
        };
        Self {
            painter,
            font,
            view,
            block,
            strip_bottom: block.top() + strip_height,
            strips: [colour, palette.mix(colour, 0.55)].map(fill),
            bodies: [palette.mix(colour, 0.28), palette.mix(colour, 0.16)].map(fill),
            label_colour: match style {
                ClipStyle::Normal => palette.on(colour),
                ClipStyle::Automation => palette.muted,
                ClipStyle::Muted => palette.on(fill(colour)),
            },
            style,
            state,
        }
    }

    pub(super) fn draw(&self, track: &Track, index: usize, clip: &Clip, preview: Option<FadeEdit>) {
        let audio = clip.audio();
        let sound = audio.map(|audio| Waveform::load(audio, self.state.status, self.state.handle));
        let missing = matches!(sound, Some(Waveform::Missing));
        let notes = clip.notes();
        let mut note_preview = None;
        let ([fade_in, fade_out], overridden) = Fade::for_clip(track, index, clip, preview);
        for (visible, (rect, start, pass)) in self.view.clip_passes(clip, self.block).enumerate() {
            let (strip, body) = rect.split_top_bottom_at_y(self.strip_bottom.min(rect.bottom()));
            let first = pass == 0;
            let last = pass + 1 == clip.loops();
            let pass = usize::from(!first);
            let ink = match self.style {
                ClipStyle::Normal => self.strips[pass],
                ClipStyle::Automation | ClipStyle::Muted => self.state.palette.muted,
            };
            if missing {
                self.draw_missing(rect, visible == 0);
            } else {
                self.painter.rect_filled(strip, 0, self.strips[pass]);
            }
            if body.is_positive() {
                if !missing {
                    self.painter.rect_filled(body, 0, self.bodies[pass]);
                }
                if let Some((audio, sound)) = audio.zip(sound.as_ref()) {
                    let painter = self.painter.with_clip_rect(body);
                    let beat_at = |x| self.view.beat_at(x - self.block.left());
                    let source_seconds_per_beat =
                        audio.source_seconds_per_beat(self.state.project.tempo());
                    let pass_fades = [fade_in.filter(|_| first), fade_out.filter(|_| last)];
                    let offset = [audio.offset(), audio.loop_offset()][pass];
                    sound.draw(
                        audio.gain_db(),
                        &painter,
                        body,
                        ink,
                        |x| offset + (beat_at(x) - start) * source_seconds_per_beat,
                        |x| {
                            pass_fades
                                .iter()
                                .flatten()
                                .map(|fade| fade.gain(beat_at(x), fade.rising))
                                .fold(1.0, f32::min)
                        },
                    );
                    for fade in pass_fades.into_iter().flatten() {
                        self.draw_fade(&painter, body, fade);
                    }
                    if let Some(fade) =
                        overridden.filter(|fade| if fade.rising { first } else { last })
                    {
                        self.draw_fade(&painter, body, fade);
                    }
                } else if body.width() >= 8.0 && !notes.is_empty() {
                    note_preview
                        .get_or_insert_with(|| NotePreview::new(notes))
                        .draw(
                            &self.painter.with_clip_rect(body),
                            body,
                            self.view,
                            self.block.left(),
                            start - clip.start().beats(),
                            ink,
                        );
                }
            }
            if missing {
                continue;
            }
            // Check for a full strip, not a galley height rounded on a different grid.
            if first && self.strip_bottom <= rect.bottom() && strip.width() > 8.0 {
                let title = audio.map_or_else(
                    || clip_label(clip),
                    |audio| {
                        let file = audio.file();
                        let stem = Path::new(file)
                            .file_stem()
                            .and_then(|stem| stem.to_str())
                            .unwrap_or(file);
                        let cents = audio.pitch_cents();
                        if cents == 0 {
                            stem.to_owned()
                        } else {
                            format!("{stem} {}", shift_label(cents))
                        }
                    },
                );
                let mut padding = [4.0; 2];
                if !matches!(self.style, ClipStyle::Automation) {
                    for (side, handle) in self.view.fade_handles(clip, self.block) {
                        if strip.contains_rect(handle) {
                            padding[usize::from(side == FadeSide::Out)] = 10.0;
                        }
                    }
                }
                self.draw_title(strip, title, padding);
            } else if !first {
                self.divider(self.painter, rect);
            }
        }
    }

    fn draw_fade(&self, painter: &Painter, body: Rect, fade: Fade) {
        let left = self.block.left() + self.view.x_of(fade.start);
        let right = self.block.left() + self.view.x_of(fade.end);
        let span = body
            .with_min_x(body.left().max(left))
            .with_max_x(body.right().min(right));
        if !span.is_positive() {
            return;
        }
        if fade.joint {
            painter.rect_filled(span, 0, self.state.palette.foreground.gamma_multiply(0.2));
        }
        for rising in [true, false]
            .into_iter()
            .filter(|&rising| fade.joint || rising == fade.rising)
        {
            let points: Vec<_> = (0..=24)
                .map(|i| {
                    let x = lerp(span.x_range(), i as f32 / 24.0);
                    let gain = fade.gain(self.view.beat_at(x - self.block.left()), rising);
                    pos2(x, lerp(body.bottom()..=body.top(), gain))
                })
                .collect();
            // The strip's text ink may be close to the waveform fill in either theme.
            painter.add(Shape::line(
                points.clone(),
                (3.0, self.state.palette.on(self.label_colour)),
            ));
            painter.add(Shape::line(points, (1.25, self.label_colour)));
        }
    }

    fn draw_title(&self, strip: Rect, title: String, [left, right]: [f32; 2]) {
        let mut job = LayoutJob::simple_singleline(title, self.font.clone(), self.label_colour);
        let width = (strip.width() - left - right).max(0.0);
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = self.painter.fonts_mut(|fonts| fonts.layout_job(job));
        let size = galley.size();
        if size.x <= width
            && (!galley.elided || galley.rows.first().is_some_and(|row| row.glyphs.len() >= 4))
        {
            self.painter.with_clip_rect(strip).galley(
                pos2(strip.left() + left, strip.center().y - size.y / 2.0),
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

    fn draw_missing(&self, rect: Rect, first_visible: bool) {
        let ink = match self.style {
            ClipStyle::Normal => self.state.palette.red,
            ClipStyle::Automation | ClipStyle::Muted => self.state.palette.muted,
        };
        let painter = self.painter.with_clip_rect(rect);
        hatch(&painter, rect, ink);
        if first_visible {
            painter.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                "missing",
                self.font.clone(),
                ink,
            );
        } else {
            self.divider(&painter, rect);
        }
    }
}

#[derive(Clone, Copy)]
struct Fade {
    start: f64,
    end: f64,
    curve: FadeCurve,
    rising: bool,
    joint: bool,
}

impl Fade {
    fn for_clip(
        track: &Track,
        index: usize,
        clip: &Clip,
        preview: Option<FadeEdit>,
    ) -> ([Option<Self>; 2], Option<Self>) {
        let Some(audio) = clip.audio() else {
            return ([None; 2], None);
        };
        let [fade_in, fade_out] = preview.map_or_else(
            || [audio.fade_in(), audio.fade_out()],
            |edit| edit.lengths(audio),
        );
        let start = clip.start().beats();
        let end = clip.end().beats();
        let first = clip.first_pass_length().beats();
        let last = clip.last_pass_length().beats();
        let [authored_in, authored_out] = [
            (fade_in > 0.0).then(|| Self {
                start,
                end: start + fade_in.min(first),
                curve: audio.curve(),
                rising: true,
                joint: false,
            }),
            (fade_out > 0.0).then(|| Self {
                start: end - fade_out.min(last),
                end,
                curve: audio.curve(),
                rising: false,
                joint: false,
            }),
        ];
        let incoming = Self::joint(track, index, true);
        let outgoing = Self::joint(track, index + 1, false);
        // Let the handle show the stored fade without replacing the audible joint.
        let overridden = preview.and_then(|edit| match edit.side {
            FadeSide::In if incoming.is_some() => authored_in,
            FadeSide::Out if outgoing.is_some() => authored_out,
            _ => None,
        });
        (
            [incoming.or(authored_in), outgoing.or(authored_out)],
            overridden,
        )
    }

    fn joint(track: &Track, index: usize, rising: bool) -> Option<Self> {
        let half = track.crossfade_beats(index) / 2.0;
        if half <= 0.0 {
            return None;
        }
        let later = track.clips().get(index)?;
        let center = later.start().beats();
        Some(Self {
            start: center - half,
            end: center + half,
            curve: later.audio()?.curve(),
            rising,
            joint: true,
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the DSP evaluates normalized fade progress in f32"
    )]
    fn gain(self, beat: f64, rising: bool) -> f32 {
        let span = self.end - self.start;
        if span <= 0.0 {
            return 1.0;
        }
        let position = if rising {
            beat - self.start
        } else {
            self.end - beat
        };
        fade_gain(self.curve, (position / span) as f32)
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
