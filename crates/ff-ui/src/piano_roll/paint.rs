use egui::{Align2, FontId, Painter, Rect, Stroke, StrokeKind, Ui, pos2};
use ff_core::Note;
use ff_engine::Status;

use super::{Editor, view::View};
use crate::Palette;

pub(crate) fn outline(ui: &Ui, rect: Rect, palette: &Palette) {
    ui.painter()
        .rect_stroke(rect, 0, (1.0, palette.accent), StrokeKind::Inside);
}

pub(super) fn draw(
    ui: &Ui,
    grid: Rect,
    editor: &Editor,
    notes: &[Note],
    status: &Status,
    palette: &Palette,
) {
    if !grid.is_positive() {
        return;
    }
    let view = editor.view;
    let outer = ui.max_rect();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let ruler = Rect::from_min_max(
        pos2(grid.left(), outer.top()),
        pos2(grid.right(), grid.top()),
    );
    let rows = Rect::from_min_max(pos2(outer.left(), grid.top()), grid.max);
    let row_painter = ui.painter().with_clip_rect(rows);
    let hover = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|pos| rows.contains(*pos));
    for pitch in (0..=view.top_pitch).rev() {
        let top = grid.top() + view.y_of(pitch);
        if top >= grid.bottom() {
            break;
        }
        let row = Rect::from_min_max(
            pos2(rows.left(), top),
            pos2(rows.right(), top + view.row_height),
        );
        let step = pitch % 12;
        let black = matches!(step, 1 | 3 | 6 | 8 | 10);
        row_painter.rect_filled(
            row,
            0,
            if black {
                palette.dark_background
            } else {
                palette.background
            },
        );
        row_painter.hline(row.x_range(), top, (1.0, palette.lighter_background));
        if step == 0 || hover.is_some_and(|pos| pos.y >= top && pos.y < row.bottom()) {
            let name = [
                "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
            ][usize::from(step)];
            let octave = i16::from(pitch / 12) - 1;
            row_painter.text(
                pos2(rows.left() + 4.0, row.center().y),
                Align2::LEFT_CENTER,
                format!("{name}{octave}"),
                font.clone(),
                palette.foreground,
            );
        }
    }
    let painter = ui.painter().with_clip_rect(grid);
    let ruler_painter = ui.painter().with_clip_rect(ruler);
    ruler_painter.rect_filled(ruler, 0, palette.dark_background);
    let x = |beat| grid.left() + view.x_of(beat);
    let region = status.transport.loop_region;
    if region.on {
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
        let rect = view.note_rect(note).translate(shift);
        if rect.intersects(grid) {
            let brightness = 0.4 + f32::from(note.vel() - 1) / 126.0 * 0.6;
            painter.rect(
                rect,
                0,
                palette.accent.gamma_multiply(brightness),
                (
                    1.0,
                    if editor.selected.contains(note.id()) {
                        palette.foreground
                    } else {
                        palette.background
                    },
                ),
                StrokeKind::Inside,
            );
        }
    }
    let cursor = view
        .rect(editor.cursor.0, view.step(), editor.cursor.1)
        .translate(shift);
    if cursor.intersects(grid) {
        painter.rect_stroke(cursor, 0, (1.0, palette.accent), StrokeKind::Inside);
    }
    let head = x(status.transport.position);
    if grid.x_range().contains(head) {
        ui.painter()
            .vline(head, ruler.top()..=grid.bottom(), (1.0, palette.accent));
    }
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
    let divisions = f64::from(divisions);
    let mut index = (view.first_beat * divisions).ceil();
    let end = view.beat_at(grid.width());
    while index / divisions <= end {
        let beat = index / divisions;
        let bar = (beat / 4.0 - (beat / 4.0).round()).abs() < 1e-8;
        let whole = (beat - beat.round()).abs() < 1e-8;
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
        let next = index + 1.0;
        if next <= index {
            break;
        }
        index = next;
    }
}
