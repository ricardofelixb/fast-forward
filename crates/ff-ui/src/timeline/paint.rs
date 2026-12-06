use std::{path::Path, sync::Arc};

use egui::{Align2, Color32, FontId, Painter, Rect, StrokeKind, TextStyle, Ui, pos2, vec2};
use ff_core::{AudioClip, Clip, Ticks, Track};
use ff_engine::{SessionHandle, Status, live::TransportStatus, media::Peaks};

use super::{Selection, Timeline, clip_label, row, view::View};
use crate::Palette;

#[derive(Clone, Copy)]
pub(crate) struct PaintState<'a> {
    pub(crate) handle: &'a SessionHandle,
    pub(crate) status: &'a Status,
    pub(crate) tempo: f64,
    pub(crate) palette: &'a Palette,
}

impl Timeline {
    pub(crate) fn draw(
        &self,
        ui: &Ui,
        pane: Rect,
        tracks: &[Arc<Track>],
        selection: Option<Selection<'_>>,
        state: PaintState<'_>,
    ) {
        let palette = state.palette;
        let transport = &state.status.transport;
        if !pane.is_positive() {
            return;
        }
        let row_height = ui.spacing().interact_size.y;
        let view = self.view;
        let painter = ui.painter().with_clip_rect(pane);
        let font = TextStyle::Monospace.resolve(ui.style());
        let ruler = row(pane, row_height, 0).intersect(pane);
        draw_ruler(&painter, ruler, view, &font, transport, palette);
        draw_grid(&painter, pane, row_height, tracks.len(), view, palette);
        let last_beat = view.beat_at(pane.width());
        for (index, track) in tracks.iter().enumerate() {
            let lane = row(pane, row_height, index + 1).intersect(pane);
            if !lane.is_positive() {
                break;
            }
            let block = lane.shrink2(vec2(0.0, 1.0));
            let clips = track.clips();
            let first = clips.partition_point(|clip| clip.end().beats() <= view.first_beat);
            let colour = palette.track_colour(track.id());
            let repeat_fill = palette.mix(colour, 0.55);
            let label_color = palette.on(colour);
            for clip in &clips[first..] {
                if clip.start().beats() >= last_beat {
                    break;
                }
                if draw_audio(&painter, block, view, &font, clip, colour, state) {
                    continue;
                }
                for (rect, first_pass) in view.clip_rects(clip, block) {
                    painter.rect_filled(rect, 0, if first_pass { colour } else { repeat_fill });
                    if first_pass {
                        text_if_fits(&painter, rect, clip_label(clip), &font, label_color);
                    } else if rect.left() > lane.left() {
                        painter.vline(rect.left(), rect.y_range(), (1.0, palette.background));
                    }
                }
            }
            if let Some(selection) = selection.filter(|selection| selection.lane == index) {
                if let Some(clip) = selection.clip {
                    let span = span_rect(view, block, clip.start().beats(), clip.end().beats());
                    if span.is_positive() {
                        painter.rect_stroke(span, 0, (1.0, palette.accent), StrokeKind::Outside);
                    }
                }
                let start = View::beat_of_bar(self.bar);
                let bar = span_rect(view, lane, start, start + Ticks::BAR.beats());
                if bar.is_positive() {
                    painter.rect_stroke(bar, 0, (1.0, palette.foreground), StrokeKind::Inside);
                }
            }
        }
        if let Some(preview) = self.preview {
            let block = row(pane, row_height, preview.lane + 1)
                .intersect(pane)
                .shrink2(vec2(0.0, 1.0));
            let span = span_rect(view, block, preview.start.beats(), preview.end);
            if span.is_positive() {
                let color = if preview.allowed {
                    palette.accent
                } else {
                    palette.muted
                };
                painter.rect_stroke(span, 0, (2.0, color), StrokeKind::Inside);
            }
        }
        let head = pane.left() + view.x_of(transport.position);
        if pane.x_range().contains(head) {
            let color = if state.status.recording {
                palette.red
            } else if transport.playing {
                palette.green
            } else {
                palette.accent
            };
            painter.vline(head, pane.y_range(), (1.0, color));
            let cap = Rect::from_min_size(pos2(head - 3.5, ruler.top()), vec2(7.0, 5.0));
            painter.with_clip_rect(ruler).rect_filled(cap, 0, color);
        }
    }
}

fn draw_audio(
    painter: &Painter,
    block: Rect,
    view: View,
    font: &FontId,
    clip: &Clip,
    colour: Color32,
    state: PaintState<'_>,
) -> bool {
    let Some(audio) = clip.audio() else {
        return false;
    };
    let file = audio.file();
    let missing = state
        .status
        .missing_audio
        .binary_search_by(|path| path.as_str().cmp(file))
        .is_ok();
    let palette = state.palette;
    let peaks = if missing {
        None
    } else {
        state.handle.peaks(file)
    };
    let sound = Waveform {
        audio,
        peaks: peaks.as_deref(),
        seconds_per_beat: 60.0 / state.tempo,
    };
    let (label, label_color) = if missing {
        ("missing", palette.red)
    } else {
        (
            Path::new(file)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(file),
            palette.foreground,
        )
    };
    let fill = palette.mix(colour, 0.2);
    for (index, (rect, start, first)) in view.clip_passes(clip, block).enumerate() {
        let painter = painter.with_clip_rect(rect);
        if missing {
            hatch(&painter, rect, palette.red);
        } else {
            painter.rect_filled(rect, 0, fill);
            sound.draw(&painter, rect, view, block.left(), start, colour);
        }
        if index == 0 {
            painter.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                label,
                font.clone(),
                label_color,
            );
        } else if !first && rect.left() > block.left() {
            painter.vline(rect.left(), rect.y_range(), (1.0, palette.background));
        }
    }
    true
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

fn span_rect(view: View, lane: Rect, start: f64, end: f64) -> Rect {
    Rect::from_min_max(
        pos2(lane.left() + view.x_of(start), lane.top()),
        pos2(lane.left() + view.x_of(end), lane.bottom()),
    )
    .intersect(lane)
}

// Include the bar intersecting the left edge for any of its beats still in view.
fn bars(view: View, rect: Rect) -> impl Iterator<Item = (u64, f32)> {
    let first = View::bar_of(view.first_beat);
    let last = View::bar_of(view.beat_at(rect.width()));
    (first..=last)
        .map(move |bar| (bar, rect.left() + view.x_of(View::beat_of_bar(bar))))
        .take_while(move |&(_, x)| x < rect.right())
}

fn draw_grid(
    painter: &Painter,
    pane: Rect,
    row_height: f32,
    track_count: usize,
    view: View,
    palette: &Palette,
) {
    let rows = Rect::from_min_max(
        row(pane, row_height, 0).left_bottom(),
        row(pane, row_height, track_count).right_bottom(),
    )
    .intersect(pane);
    if !rows.is_positive() {
        return;
    }
    for index in (1..=track_count).step_by(2) {
        let lane = row(pane, row_height, index).intersect(rows);
        if !lane.is_positive() {
            break;
        }
        painter.rect_filled(lane, 0, palette.dark_background);
    }
    let stride = u64::from(view.line_stride());
    let faint = palette.muted.gamma_multiply(0.35);
    for (bar, x) in bars(view, rows) {
        if x >= rows.left() && (bar - 1).is_multiple_of(stride) {
            let color = if (bar - 1).is_multiple_of(4) {
                palette.muted
            } else {
                faint
            };
            painter.vline(x, rows.y_range(), (1.0, color));
        }
    }
}

fn draw_ruler(
    painter: &Painter,
    ruler: Rect,
    view: View,
    font: &FontId,
    transport: &TransportStatus,
    palette: &Palette,
) {
    let painter = painter.with_clip_rect(ruler);
    painter.rect_filled(ruler, 0, palette.dark_background);
    let region = transport.loop_region;
    if region.on {
        let band = span_rect(view, ruler, region.start, region.end);
        if band.is_positive() {
            painter.rect_filled(band, 0, palette.selection);
            painter.hline(band.x_range(), band.bottom() - 1.0, (1.0, palette.accent));
        }
    }

    let last_bar = View::bar_of(view.beat_at(ruler.width()));
    let digits = last_bar.ilog10() + 1;
    let glyph_width = painter.fonts_mut(|fonts| fonts.glyph_width(font, '0'));
    let label_width = (digits + 2) as f32 * glyph_width;
    let label_stride = u64::from(view.label_stride(label_width));
    let line_stride = u64::from(view.line_stride());
    let beat_width = view.x_of(view.first_beat + 1.0);
    let tick = (1.0, palette.dark_foreground);
    for (bar, x) in bars(view, ruler) {
        if x >= ruler.left() {
            if (bar - 1).is_multiple_of(label_stride) {
                painter.vline(x, ruler.y_range(), tick);
                let cell = Rect::from_min_max(pos2(x + 4.0, ruler.top()), ruler.max);
                text_if_fits(&painter, cell, bar.to_string(), font, palette.foreground);
            } else if (bar - 1).is_multiple_of(line_stride) {
                painter.vline(x, ruler.bottom() - 4.0..=ruler.bottom(), tick);
            }
        }
        if beat_width >= 12.0 {
            for beat in 1..4 {
                let x = x + beat_width * beat as f32;
                if (ruler.left()..ruler.right()).contains(&x) {
                    painter.vline(
                        x,
                        ruler.bottom() - 2.0..=ruler.bottom(),
                        (1.0, palette.muted),
                    );
                }
            }
        }
    }
    if region.on {
        for beat in [region.start, region.end] {
            let x = ruler.left() + view.x_of(beat);
            if ruler.x_range().contains(x) {
                painter.vline(x, ruler.y_range(), (1.0, palette.accent));
            }
        }
    }
}

fn text_if_fits(painter: &Painter, rect: Rect, text: String, font: &FontId, color: Color32) {
    let galley = painter.layout_no_wrap(text, font.clone(), color);
    let size = galley.size();
    if size.x <= rect.width() && size.y <= rect.height() {
        painter.galley(
            pos2(rect.left(), rect.center().y - size.y / 2.0),
            galley,
            color,
        );
    }
}
