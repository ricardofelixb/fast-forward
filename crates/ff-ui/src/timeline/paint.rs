use std::{path::Path, sync::Arc};

use egui::{Color32, FontId, Painter, Rect, StrokeKind, TextStyle, Ui, pos2, vec2};
use ff_core::{AudioClip, Ticks, Track};
use ff_engine::{SessionHandle, Status, live::TransportStatus, media::Peaks};

use super::{Selection, Timeline, clip_label, row, view::View};
use crate::Palette;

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
        let PaintState {
            handle,
            status,
            tempo,
            palette,
        } = state;
        let transport = &status.transport;
        if !pane.is_positive() {
            return;
        }
        let row_height = ui.spacing().interact_size.y;
        let view = self.view;
        let painter = ui.painter().with_clip_rect(pane);
        let font = TextStyle::Monospace.resolve(ui.style());
        let ruler = row(pane, row_height, 0).intersect(pane);
        draw_ruler(&painter, ruler, view, &font, transport, palette);
        let last_beat = view.beat_at(pane.width());
        let repeat_fill = palette.accent.gamma_multiply(0.55);
        let label_color = palette.on_accent();
        for index in 0..self.lane_count {
            let lane = row(pane, row_height, index + 1).intersect(pane);
            if !lane.is_positive() {
                break;
            }
            if index % 2 == 0 {
                painter.rect_filled(lane, 0, palette.dark_background);
            }
            let Some(track) = tracks.get(index) else {
                continue;
            };
            let block = lane.shrink2(vec2(0.0, 1.0));
            let clips = track.clips();
            let first = clips.partition_point(|clip| clip.end().beats() <= view.first_beat);
            for clip in &clips[first..] {
                if clip.start().beats() >= last_beat {
                    break;
                }
                if let Some(audio) = clip.audio() {
                    let missing = status
                        .missing_audio
                        .binary_search_by(|file| file.as_str().cmp(audio.file()))
                        .is_ok();
                    let peaks = if missing {
                        None
                    } else {
                        handle.peaks(audio.file())
                    };
                    let sound = Waveform {
                        audio,
                        peaks: peaks.as_deref(),
                        seconds_per_beat: 60.0 / tempo,
                    };
                    for (index, (rect, start, first)) in view.clip_passes(clip, block).enumerate() {
                        let painter = painter.with_clip_rect(rect);
                        if missing {
                            hatch(&painter, rect, palette.red);
                        } else {
                            painter.rect_filled(rect, 0, palette.accent.gamma_multiply(0.2));
                            sound.draw(&painter, rect, view, block.left(), start, palette.accent);
                        }
                        if index == 0 {
                            let label = if missing {
                                "missing"
                            } else {
                                Path::new(audio.file())
                                    .file_stem()
                                    .and_then(|stem| stem.to_str())
                                    .unwrap_or(audio.file())
                            };
                            text_if_fits(
                                &painter,
                                rect,
                                label.to_owned(),
                                &font,
                                if missing {
                                    palette.red
                                } else {
                                    palette.foreground
                                },
                            );
                        } else if !first && rect.left() > lane.left() {
                            painter.vline(rect.left(), rect.y_range(), (1.0, palette.background));
                        }
                    }
                    continue;
                }
                for (rect, first_pass) in view.clip_rects(clip, block) {
                    painter.rect_filled(
                        rect,
                        0,
                        if first_pass {
                            palette.accent
                        } else {
                            repeat_fill
                        },
                    );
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
            painter.vline(head, pane.y_range(), (1.0, palette.accent));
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
        let mut x = rect.left();
        while x < rect.right() {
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
            x = next;
        }
    }
}

fn hatch(painter: &Painter, rect: Rect, color: Color32) {
    painter.rect_filled(rect, 0, color.gamma_multiply(0.12));
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            (1.0, color.gamma_multiply(0.4)),
        );
        x += 6.0;
    }
}

fn span_rect(view: View, lane: Rect, start: f64, end: f64) -> Rect {
    Rect::from_min_max(
        pos2(lane.left() + view.x_of(start), lane.top()),
        pos2(lane.left() + view.x_of(end), lane.bottom()),
    )
    .intersect(lane)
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
    let x_of = |beat| ruler.left() + view.x_of(beat);
    let region = transport.loop_region;
    if region.on {
        let band = Rect::from_min_max(
            pos2(x_of(region.start), ruler.top()),
            pos2(x_of(region.end), ruler.bottom()),
        )
        .intersect(ruler);
        if band.is_positive() {
            painter.rect_filled(band, 0, palette.selection);
            painter.hline(band.x_range(), band.bottom() - 1.0, (1.0, palette.accent));
        }
    }

    let first_bar = View::bar_of(view.first_beat);
    let bar_width = view.x_of(view.first_beat + Ticks::BAR.beats());
    let last_bar = View::bar_of(view.beat_at(ruler.width()));
    let number_width = painter
        .layout_no_wrap(last_bar.to_string(), font.clone(), palette.foreground)
        .size()
        .x;
    let stride = [1, 2, 4]
        .into_iter()
        .find(|&stride| bar_width * stride as f32 >= number_width)
        .unwrap_or(8);
    for bar in first_bar..=last_bar {
        let x = x_of(View::beat_of_bar(bar));
        if x >= ruler.right() {
            break;
        }
        if x >= ruler.left() {
            painter.vline(
                x,
                (ruler.bottom() - 4.0)..=ruler.bottom(),
                (1.0, palette.foreground),
            );
            if (bar - 1).is_multiple_of(stride) {
                let cell = Rect::from_min_max(pos2(x, ruler.top()), ruler.max);
                text_if_fits(&painter, cell, bar.to_string(), font, palette.foreground);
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
