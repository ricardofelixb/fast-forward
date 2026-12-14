use std::sync::Arc;

use egui::{
    Color32, FontId, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui,
    WidgetInfo, pos2,
};
use ff_core::{Clip, Project, Ticks, Track};
use ff_engine::{SessionHandle, Status, live::TransportStatus};

use super::{
    Selection, Timeline,
    automation::EnvelopePaint,
    clip_paint::{ClipPainter, ClipStyle},
    view::{Hit, Rows, View},
};
use crate::{Palette, motion::Motion, plugin_catalog::Plugin};

#[derive(Clone, Copy)]
pub(crate) struct PaintState<'a> {
    pub(crate) handle: &'a SessionHandle,
    pub(crate) status: &'a Status,
    pub(crate) project: &'a Project,
    pub(crate) palette: &'a Palette,
    pub(crate) effects: &'a [Plugin],
    pub(crate) motion: Option<&'a Motion>,
    pub(crate) hover: Option<Pos2>,
}

fn draw_fade_handles(
    ui: &Ui,
    painter: &Painter,
    view: View,
    block: Rect,
    clip: &Clip,
    ink: Color32,
) {
    for (side, rect) in view.fade_handles(clip, block) {
        let label = side.label();
        // The timeline's single pointer response owns the drag; this node names the handle.
        let handle = ui.interact(rect, ui.scope_id().with((clip.id(), label)), Sense::hover());
        handle.widget_info(|| WidgetInfo::labeled(Role::Slider, handle.enabled(), label));
        painter.rect_filled(rect, 0, ink);
    }
}

impl Timeline {
    pub(crate) fn draw(
        &self,
        ui: &Ui,
        pane: Rect,
        rows: Rows,
        tracks: &[Arc<Track>],
        selection: Option<Selection<'_>>,
        state: PaintState<'_>,
    ) {
        let palette = state.palette;
        let transport = &state.status.transport;
        if !pane.is_positive() {
            return;
        }
        let view = self.view;
        let automation = self.in_automation_mode();
        let painter = ui.painter().with_clip_rect(pane);
        let font = TextStyle::Monospace.resolve(ui.style());
        let ruler = rows.ruler(pane).intersect(pane);
        let grid = BarGrid::new(&painter, ruler, view, &font);
        draw_ruler(&painter, ruler, grid, &font, transport, palette);
        draw_grid(&painter, pane, rows, tracks.len(), grid, palette);
        let last_beat = view.beat_at(pane.width());
        let hover = self.hovered_clip(ui, pane, rows, tracks);
        for (index, track) in tracks.iter().enumerate() {
            let full_row = rows.lane(pane, index);
            let lane = full_row.intersect(pane);
            if !lane.is_positive() {
                break;
            }
            let block = rows.clip_block(pane, index);
            let clips = track.clips();
            let first = clips.partition_point(|clip| clip.end().beats() <= view.first_beat);
            let colour = palette.track_colour(track.id());
            let painters = [false, true].map(|muted| {
                let style = ClipStyle::new(automation, muted);
                ClipPainter::new(
                    &painter, &font, view, block, rows.strip, colour, state, style,
                )
            });
            for (offset, clip) in clips[first..].iter().enumerate() {
                if clip.start().beats() >= last_beat {
                    break;
                }
                let fade = self
                    .preview
                    .filter(|preview| preview.lane == index && preview.start == clip.start())
                    .and_then(|preview| preview.fade);
                painters[usize::from(clip.muted())].draw(track, first + offset, clip, fade);
                if !automation {
                    draw_fade_handles(ui, &painter, view, block, clip, palette.on(colour));
                }
                if !automation && let Some(motion) = state.motion {
                    draw_edit_outline(&painter, view, block, clip, motion, palette.cyan);
                }
            }
            if !automation && selection.is_some_and(|selection| selection.lane == index) {
                let start = View::beat_of_bar(self.bar);
                let bar = span_rect(view, lane, start, start + Ticks::BAR.beats());
                if bar.is_positive() {
                    painter.rect_stroke(bar, 0, (1.0, palette.foreground), StrokeKind::Inside);
                }
            }
            if !automation && self.time_range.is_none() {
                self.draw_clip_selection(
                    &painter,
                    block,
                    clips[first..]
                        .iter()
                        .take_while(|clip| clip.start().beats() < last_beat),
                    selection
                        .filter(|selection| selection.lane == index)
                        .and_then(|selection| selection.clip),
                    palette.foreground,
                );
            }
            if !automation {
                self.draw_time_range(&painter, block, rows, track, palette.accent);
            }
            if let Some((lane_index, clip, point)) = hover
                && lane_index == index
                && block.contains(point)
            {
                let span = span_rect(view, block, clip.start().beats(), clip.end().beats());
                painter.rect_stroke(span, 0, (1.0, palette.dark_foreground), StrokeKind::Inside);
            }
            if automation {
                let envelope = self.envelope(state.project, track);
                let cursor = self
                    .automation_cursor
                    .filter(|_| selection.is_some_and(|selection| selection.lane == index));
                envelope.draw(
                    &painter.with_clip_rect(lane),
                    full_row,
                    view,
                    EnvelopePaint {
                        cursor,
                        hover: state
                            .hover
                            .filter(|&point| lane.contains(point) && point.y < full_row.bottom()),
                        preview: self.breakpoint_preview(track),
                        font: &font,
                        palette,
                        effects: state.effects,
                    },
                );
            }
        }
        self.draw_foreground(&painter, pane, rows, ruler, state);
    }

    fn draw_time_range(
        &self,
        painter: &Painter,
        block: Rect,
        rows: Rows,
        track: &Track,
        accent: Color32,
    ) {
        let Some(range) = self
            .time_range
            .as_ref()
            .filter(|range| range.tracks.contains(&track.key()))
        else {
            return;
        };
        let body = block.with_min_y(rows.strip_bottom(block));
        let band = if body.is_positive() { body } else { block };
        let span = span_rect(self.view, band, range.start.beats(), range.end.beats());
        if span.is_positive() {
            painter.rect_filled(span, 0, accent.gamma_multiply(0.25));
            painter.rect_stroke(span, 0, (2.0, accent), StrokeKind::Inside);
        }
    }

    fn draw_clip_selection<'a>(
        &self,
        painter: &Painter,
        block: Rect,
        clips: impl Iterator<Item = &'a Clip>,
        primary: Option<&Clip>,
        ink: Color32,
    ) {
        for clip in clips.filter(|clip| {
            self.clip_selection.as_ref().map_or_else(
                || primary.is_some_and(|primary| primary.id() == clip.id()),
                |selection| selection.contains(clip.id()),
            )
        }) {
            let span = span_rect(self.view, block, clip.start().beats(), clip.end().beats());
            if span.is_positive() {
                painter.rect_stroke(span, 0, (2.0, ink), StrokeKind::Outside);
            }
        }
    }

    fn hovered_clip<'a>(
        &self,
        ui: &Ui,
        pane: Rect,
        rows: Rows,
        tracks: &'a [Arc<Track>],
    ) -> Option<(usize, &'a Clip, Pos2)> {
        if self.in_automation_mode() || self.drag.is_some() || !ui.rect_contains_pointer(pane) {
            return None;
        }
        let point = ui.input(|input| input.pointer.hover_pos())?;
        match self.view.hit_test(pane, rows, tracks, point)? {
            Hit::Lane {
                index,
                clip: Some((clip, _)),
                ..
            } => Some((index, clip, point)),
            _ => None,
        }
    }

    fn draw_foreground(
        &self,
        painter: &Painter,
        pane: Rect,
        rows: Rows,
        ruler: Rect,
        state: PaintState<'_>,
    ) {
        let palette = state.palette;
        let view = self.view;
        let transport = &state.status.transport;
        if let Some(preview) = self.preview.filter(|preview| preview.fade.is_none()) {
            let block = rows.clip_block(pane, preview.lane);
            let span = span_rect(view, block, preview.start.beats(), preview.end);
            if span.is_positive() {
                let color = if preview.allowed {
                    palette.accent
                } else {
                    palette.muted
                };
                if preview.duplicate && preview.allowed {
                    painter.rect_filled(span, 0, color.gamma_multiply(0.2));
                }
                painter.rect_stroke(span, 0, (2.0, color), StrokeKind::Inside);
            }
        }
        if let Some(beat) = self.automation_cursor {
            let x = pane.left() + view.x_of(beat.beats());
            if pane.x_range().contains(x) {
                painter.vline(x, pane.y_range(), (1.0, palette.foreground));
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
            let tip = ruler.bottom();
            painter.vline(head, tip..=pane.bottom(), (1.0, color));
            painter.with_clip_rect(ruler).add(Shape::convex_polygon(
                vec![
                    pos2(head - 4.5, tip - 7.0),
                    pos2(head + 4.5, tip - 7.0),
                    pos2(head, tip),
                ],
                color,
                Stroke::NONE,
            ));
        }
    }
}

fn draw_edit_outline(
    painter: &Painter,
    view: View,
    block: Rect,
    clip: &Clip,
    motion: &Motion,
    cyan: Color32,
) {
    let span = span_rect(view, block, clip.start().beats(), clip.end().beats());
    if span.is_positive()
        && let Some(color) = motion.outline(painter.ctx(), clip.id(), cyan)
    {
        painter.rect_stroke(span, 0, (2.0, color), StrokeKind::Inside);
    }
}

fn span_rect(view: View, lane: Rect, start: f64, end: f64) -> Rect {
    Rect::from_min_max(
        pos2(lane.left() + view.x_of(start), lane.top()),
        pos2(lane.left() + view.x_of(end), lane.bottom()),
    )
    .intersect(lane)
}

#[derive(Clone, Copy)]
struct BarGrid {
    view: View,
    label_stride: u64,
}

impl BarGrid {
    fn new(painter: &Painter, ruler: Rect, view: View, font: &FontId) -> Self {
        let digits = View::bar_of(view.beat_at(ruler.width())).ilog10() + 1;
        let digit_width = painter.fonts_mut(|fonts| {
            ('0'..='9')
                .map(|digit| fonts.glyph_width(font, digit))
                .fold(0.0, f32::max)
        });
        // Budget for the widest visible number plus a gap between labels.
        let label_stride = u64::from(view.label_stride(digits as f32 * digit_width + 8.0));
        Self { view, label_stride }
    }

    // Include the bar intersecting the left edge for any of its beats still in view.
    fn bars(self, rect: Rect) -> impl Iterator<Item = (u64, f32, bool)> {
        let first = View::bar_of(self.view.first_beat);
        let last = View::bar_of(self.view.beat_at(rect.width()));
        (first..=last)
            .map(move |bar| {
                let x = rect.left() + self.view.x_of(View::beat_of_bar(bar));
                (bar, x, (bar - 1).is_multiple_of(self.label_stride))
            })
            .take_while(move |&(_, x, _)| x < rect.right())
    }
}

fn draw_grid(
    painter: &Painter,
    pane: Rect,
    geometry: Rows,
    track_count: usize,
    grid: BarGrid,
    palette: &Palette,
) {
    let Some(last) = track_count.checked_sub(1) else {
        return;
    };
    let rows = Rect::from_min_max(
        geometry.ruler(pane).left_bottom(),
        geometry.lane(pane, last).right_bottom(),
    )
    .intersect(pane);
    if !rows.is_positive() {
        return;
    }
    for index in (0..track_count).step_by(2) {
        let lane = geometry.lane(pane, index).intersect(rows);
        if !lane.is_positive() {
            break;
        }
        painter.rect_filled(lane, 0, palette.dark_background);
    }
    let minor = palette.muted.gamma_multiply(0.16);
    let major = palette.muted.gamma_multiply(0.30);
    for (_, x, labelled) in grid.bars(rows) {
        if x >= rows.left() {
            painter.vline(
                x,
                rows.y_range(),
                (1.0, if labelled { major } else { minor }),
            );
        }
    }
}

fn draw_ruler(
    painter: &Painter,
    ruler: Rect,
    grid: BarGrid,
    font: &FontId,
    transport: &TransportStatus,
    palette: &Palette,
) {
    let painter = painter.with_clip_rect(ruler);
    painter.rect_filled(ruler, 0, palette.dark_background);
    let view = grid.view;
    let region = transport.loop_region;
    if region.on {
        draw_loop_bracket(
            &painter,
            ruler,
            view,
            region.start,
            region.end,
            palette.accent,
        );
    }

    let beat_width = view.x_of(view.first_beat + 1.0);
    for (bar, x, labelled) in grid.bars(ruler) {
        if x >= ruler.left() {
            let (height, color) = if labelled {
                (8.0, palette.dark_foreground)
            } else {
                (3.0, palette.muted)
            };
            painter.vline(x, ruler.bottom() - height..=ruler.bottom(), (1.0, color));
            if labelled {
                // Even if shaping exceeds the width estimate, keep the next label clear.
                let next_bar = View::beat_of_bar(bar.saturating_add(grid.label_stride));
                let right = (ruler.left() + view.x_of(next_bar)).min(ruler.right());
                let cell =
                    Rect::from_min_max(pos2(x + 4.0, ruler.top()), pos2(right, ruler.bottom()));
                text_if_fits(&painter, cell, bar.to_string(), font, palette.foreground);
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
}

fn draw_loop_bracket(
    painter: &Painter,
    ruler: Rect,
    view: View,
    start: f64,
    end: f64,
    color: Color32,
) {
    let band = span_rect(view, ruler, start, end);
    if !band.is_positive() {
        return;
    }
    let y = ruler.top() + 4.0;
    painter.hline(band.x_range(), y, (1.0, color));
    for beat in [start, end] {
        let x = ruler.left() + view.x_of(beat);
        if ruler.x_range().contains(x) {
            painter.vline(x, y..=y + 5.0, (1.0, color));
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
