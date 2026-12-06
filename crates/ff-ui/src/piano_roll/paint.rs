use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind, Ui, pos2};
use ff_core::Clip;
use ff_engine::Status;

use super::{
    Editor,
    input::Preview,
    view::{self, View},
};
use crate::Palette;

pub(crate) fn outline(ui: &Ui, rect: Rect, palette: &Palette) {
    ui.painter()
        .rect_stroke(rect, 0, (1.0, palette.accent), StrokeKind::Inside);
}

pub(super) fn draw(
    ui: &Ui,
    (outer, grid): (Rect, Rect),
    editor: &Editor,
    clip: Option<&Clip>,
    status: &Status,
    palette: &Palette,
    track_colour: Color32,
) {
    if !grid.is_positive() {
        return;
    }
    let view = editor.view;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let ruler = Rect::from_min_max(
        pos2(grid.left(), outer.top()),
        pos2(grid.right(), grid.top()),
    );
    let gutter = Rect::from_min_max(pos2(outer.left(), grid.top()), grid.left_bottom());
    draw_rows(ui, grid, gutter, view, &font, palette);
    let painter = ui.painter().with_clip_rect(grid);
    let ruler_painter = ui.painter().with_clip_rect(ruler);
    ruler_painter.rect_filled(ruler, 0, palette.dark_background);
    let x = |beat| grid.left() + view.x_of(beat);
    if let Some(clip) = clip {
        let window = view::window(clip);
        let dim = palette.darker_background.gamma_multiply(0.65);
        for rect in [
            grid.with_max_x(x(window.start)),
            grid.with_min_x(x(window.end)),
        ] {
            let rect = rect.intersect(grid);
            if rect.is_positive() {
                painter.rect_filled(rect, 0, dim);
            }
        }
    }
    let notes = clip.map_or_default(Clip::notes);
    let preview = editor.preview(notes);
    let region = status.transport.loop_region;
    if let Some(Preview::Loop(start, end)) = preview {
        band(&ruler_painter, ruler, x(start), x(end), palette);
    } else if region.on {
        band(
            &ruler_painter,
            ruler,
            x(region.start),
            x(region.end),
            palette,
        );
    }
    grid_lines(&painter, &ruler_painter, grid, ruler, view, &font, palette);
    let shift = grid.min.to_vec2();
    for note in notes {
        let selected = editor.selected.contains(note.id());
        let local = match preview {
            Some(Preview::Notes(change)) if selected => change
                .rect(view, note, editor.range.start)
                .unwrap_or_else(|| view.note_rect(note)),
            _ => view.note_rect(note),
        };
        let rect = local.translate(shift);
        if rect.intersects(grid) {
            let share = 0.40 + 0.60 * f32::from(note.vel() - 1) / 126.0;
            painter.rect(
                rect,
                0,
                palette.mix(track_colour, share),
                (
                    1.0,
                    if selected {
                        palette.foreground
                    } else {
                        palette.background
                    },
                ),
                StrokeKind::Inside,
            );
        }
    }
    if let Some(Preview::Box(rect)) = preview {
        painter.rect_stroke(
            rect.translate(shift).intersect(grid),
            0,
            (1.0, palette.accent),
            StrokeKind::Inside,
        );
    }
    let (beat, pitch) = editor.cursor;
    let cursor = view
        .rect(beat, view.step().min(editor.range.end - beat), pitch)
        .translate(shift);
    if cursor.intersects(grid) {
        painter.rect_stroke(cursor, 0, (1.0, palette.accent), StrokeKind::Inside);
    }
    let position = status.transport.position;
    let head = x(clip.map_or(position, |clip| view::playhead(clip, position)));
    if grid.x_range().contains(head) {
        ui.painter()
            .vline(head, ruler.top()..=grid.bottom(), (1.0, palette.accent));
    }
}

fn draw_rows(ui: &Ui, grid: Rect, gutter: Rect, view: View, font: &FontId, palette: &Palette) {
    let painter = ui.painter().with_clip_rect(grid);
    let keys = ui.painter().with_clip_rect(gutter);
    let cell = ui.fonts_mut(|fonts| fonts.glyph_width(font, 'M'));
    let rows = grid.union(gutter);
    let hover = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|pos| rows.contains(*pos));
    for pitch in (0..=view.top_pitch).rev() {
        let top = grid.top() + view.y_of(pitch);
        if top >= grid.bottom() {
            break;
        }
        let row = Rect::from_min_max(
            pos2(grid.left(), top),
            pos2(grid.right(), top + view.row_height),
        );
        let step = pitch % 12;
        let black = matches!(step, 1 | 3 | 6 | 8 | 10);
        painter.rect_filled(
            row,
            0,
            if black {
                palette.dark_background
            } else {
                palette.background
            },
        );
        painter.hline(row.x_range(), top, (1.0, palette.lighter_background));

        let key = row.with_min_x(gutter.left()).with_max_x(gutter.right());
        keys.rect_filled(key, 0, palette.lighter_background);
        let key = if black {
            let black_key = key.with_max_x(key.right() - cell);
            keys.rect_filled(black_key, 0, palette.dark_background);
            black_key
        } else {
            key
        };
        keys.hline(gutter.x_range(), top, (1.0, palette.muted));
        let hovered = hover.is_some_and(|pos| pos.y >= top && pos.y < row.bottom());
        if hovered {
            keys.rect_stroke(key, 0, (1.0, palette.accent), StrokeKind::Inside);
        }
        if step == 0 || hovered {
            keys.text(
                pos2(key.left() + 4.0, row.center().y),
                Align2::LEFT_CENTER,
                pitch_name(pitch),
                font.clone(),
                palette.foreground,
            );
        }
    }
}

pub(crate) fn pitch_name(pitch: u8) -> String {
    let name = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][usize::from(pitch % 12)];
    let octave = i16::from(pitch / 12) - 1;
    format!("{name}{octave}")
}

fn band(painter: &Painter, ruler: Rect, start: f32, end: f32, palette: &Palette) {
    let band = Rect::from_min_max(pos2(start, ruler.top()), pos2(end, ruler.bottom()));
    if band.intersects(ruler) {
        painter.rect_filled(band.intersect(ruler), 0, palette.selection);
        painter.hline(
            band.intersect(ruler).x_range(),
            ruler.bottom() - 1.0,
            (1.0, palette.accent),
        );
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "grid indices are nonnegative rounded integers"
)]
fn grid_lines(
    painter: &Painter,
    ruler_painter: &Painter,
    grid: Rect,
    ruler: Rect,
    view: View,
    font: &FontId,
    palette: &Palette,
) {
    let mut divisions = view.divisions();
    // Keep only aligned coarser lines when subdivisions are too dense.
    while 1.0 / (f64::from(divisions) * view.beats_per_px) < 4.0 && divisions > 1 {
        divisions = if divisions.is_multiple_of(2) {
            divisions / 2
        } else {
            1
        };
    }
    let d = f64::from(divisions);
    let first = (view.first_beat * d).ceil() as u64;
    let last = (view.beat_at(grid.width()) * d).floor() as u64;
    for index in first..=last {
        let beat = index as f64 / d;
        let bar = index.is_multiple_of(4 * u64::from(divisions));
        let whole = index.is_multiple_of(u64::from(divisions));
        let x = grid.left() + view.x_of(beat);
        let stroke = if bar {
            Stroke::new(1.0, palette.dark_foreground)
        } else if whole {
            Stroke::new(1.0, palette.muted)
        } else {
            Stroke::new(1.0, palette.muted.gamma_multiply(0.5))
        };
        painter.vline(x, grid.y_range(), stroke);
        if bar {
            ruler_painter.text(
                pos2(x + 3.0, ruler.center().y),
                Align2::LEFT_CENTER,
                format!("{:.0}", beat / 4.0 + 1.0),
                font.clone(),
                palette.foreground,
            );
        }
    }
}
