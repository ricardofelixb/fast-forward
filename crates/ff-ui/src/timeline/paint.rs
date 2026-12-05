use std::sync::Arc;

use egui::{Color32, FontId, Painter, Rect, TextStyle, Ui, pos2, vec2};
use ff_core::{Clip, Ticks, Track};
use ff_engine::live::TransportStatus;

use super::{LANES, row, view::View};
use crate::Palette;

pub(crate) fn draw(
    ui: &Ui,
    pane: Rect,
    row_height: f32,
    tracks: &[Arc<Track>],
    view: View,
    transport: &TransportStatus,
    palette: &Palette,
) {
    if !pane.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(pane);
    let font = TextStyle::Monospace.resolve(ui.style());
    let ruler = row(pane, row_height, 0).intersect(pane);
    draw_ruler(&painter, ruler, view, &font, transport, palette);
    let last_beat = view.beat_at(pane.width());
    let repeat_fill = palette.accent.gamma_multiply(0.55);
    let label_color = palette.on_accent();
    for index in 0..LANES {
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
                    draw_label(&painter, rect, clip, &font, label_color);
                } else if rect.left() > lane.left() {
                    painter.vline(rect.left(), rect.y_range(), (1.0, palette.background));
                }
            }
        }
    }
    let head = pane.left() + view.x_of(transport.position);
    if pane.x_range().contains(head) {
        painter.vline(head, pane.y_range(), (1.0, palette.accent));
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

    let mut bar = View::bar_of(view.first_beat);
    let bar_beats = Ticks::BAR.beats();
    loop {
        let x = x_of((bar - 1) as f64 * bar_beats);
        if x >= ruler.right() {
            break;
        }
        if x >= ruler.left() {
            painter.vline(
                x,
                (ruler.bottom() - 4.0)..=ruler.bottom(),
                (1.0, palette.foreground),
            );
            let cell = Rect::from_min_max(pos2(x, ruler.top()), ruler.max);
            text_if_fits(&painter, cell, bar.to_string(), font, palette.foreground);
        }
        bar += 1;
    }
}

fn draw_label(painter: &Painter, rect: Rect, clip: &Clip, font: &FontId, color: Color32) {
    let label = if clip.loops() > 1 {
        format!("{} ×{}", clip.id(), clip.loops())
    } else {
        clip.id().to_owned()
    };
    text_if_fits(painter, rect, label, font, color);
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
