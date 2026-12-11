use egui::{Align2, Color32, FontId, Painter, Rect, Shape, Stroke, StrokeKind, Ui, pos2};
use ff_core::{Clip, PitchSet, pitch_name};
use ff_engine::Status;

use super::{
    Editor, Layout, Target,
    input::{Change, Preview, StemHit},
    view::{self, View},
};
use crate::Palette;

pub(crate) fn outline(ui: &Ui, rect: Rect, palette: &Palette) {
    ui.painter()
        .rect_stroke(rect, 0, (1.0, palette.accent), StrokeKind::Inside);
}

pub(super) fn draw(
    ui: &Ui,
    Layout { outer, grid, lane }: Layout,
    editor: &Editor,
    target: Target<'_>,
    status: &Status,
    palette: &Palette,
) {
    if !grid.is_positive() {
        return;
    }
    let clip = target.clip;
    let track_colour = palette.track_colour(target.track.id());
    let view = editor.view;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let ruler = Rect::from_min_max(
        pos2(grid.left(), outer.top()),
        pos2(grid.right(), grid.top()),
    );
    let gutter = Rect::from_min_max(pos2(outer.left(), grid.top()), grid.left_bottom());
    let painter = ui.painter().with_clip_rect(grid);
    let scale = ScaleGuide::for_target(target);
    draw_grid_rows(&painter, grid, view, scale, palette);
    let ruler_painter = ui.painter().with_clip_rect(ruler);
    ruler_painter.rect_filled(ruler, 0, palette.dark_background);
    let x = |beat| grid.left() + view.x_of(beat);
    dim_outside_clip(&painter, grid, clip, x, palette);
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
    let position = status.transport.position;
    let first_pass = clip.map_or(position, |clip| view::playhead(clip, position));
    let sounding_at = (status.transport.playing
        && clip.is_some_and(|clip| (clip.start().beats()..clip.end().beats()).contains(&position)))
    .then_some(first_pass);
    let mut sounding = 0_u128;
    let velocity_drag = match preview {
        Some(Preview::Notes(Change::Velocity(delta))) => {
            editor.velocity_drag().map(|drag| (drag, delta))
        }
        _ => None,
    };
    let mut velocity =
        lane.map(|lane| VelocityLane::new(ui, lane, grid, palette, velocity_drag.is_none()));
    let shift = grid.min.to_vec2();
    for note in notes {
        // A drag previews an edit, but doesn't change what the transport plays.
        if sounding_at
            .is_some_and(|beat| (note.start().beats()..note.end().beats()).contains(&beat))
        {
            sounding |= 1_u128 << note.pitch().midi();
        }
        let selected = editor.selected.contains(note.id());
        let original = view.note_rect(note);
        let local = match preview {
            Some(Preview::Notes(change)) if selected => change
                .rect(view, note, editor.range.start)
                .unwrap_or(original),
            _ => original,
        };
        let rect = local.translate(shift);
        let start = original.left() + shift.x;
        let stem = velocity.as_mut().filter(|_| grid.x_range().contains(start));
        let in_grid = rect.intersects(grid);
        if !in_grid && stem.is_none() {
            continue;
        }
        let value = velocity_drag
            .filter(|_| selected)
            .and_then(|(drag, delta)| drag.velocity(note.id(), delta))
            .unwrap_or_else(|| note.vel());
        let share = 0.40 + 0.60 * f32::from(value - 1) / 126.0;
        let fill = palette.mix(track_colour, share);
        if let Some(lane) = stem {
            let held = velocity_drag.is_some_and(|(drag, _)| drag.pressed == note.id());
            lane.stem(start, value, fill, selected, held);
        }
        if in_grid {
            let off_scale =
                scale.is_some_and(|scale| scale.excludes(view.pitch_at(local.center().y)));
            draw_note(&painter, rect, fill, selected, off_scale, palette);
        }
    }
    if let Some(lane) = velocity {
        lane.finish(ui, font, palette);
    }
    draw_edit_outlines(&painter, grid, editor, preview, palette.accent);
    draw_keys(
        ui,
        grid.union(gutter),
        gutter,
        view,
        palette,
        target,
        sounding,
    );
    draw_playhead(ui, ruler, grid, x(first_pass), palette.accent);
}

fn draw_playhead(ui: &Ui, ruler: Rect, grid: Rect, head: f32, colour: Color32) {
    if grid.x_range().contains(head) {
        ui.painter()
            .vline(head, ruler.top()..=grid.bottom(), (1.0, colour));
    }
}

fn draw_note(
    painter: &Painter,
    rect: Rect,
    fill: Color32,
    selected: bool,
    off_scale: bool,
    palette: &Palette,
) {
    let edge = if selected {
        (1.0, palette.foreground)
    } else if off_scale {
        (2.0, palette.yellow)
    } else {
        (1.0, palette.background)
    };
    painter.rect(rect, 0, fill, edge, StrokeKind::Inside);
    if selected && off_scale {
        let inner = rect.shrink(1.0);
        if inner.is_positive() {
            painter.rect_stroke(inner, 0, (2.0, palette.yellow), StrokeKind::Inside);
        }
    }
}

fn dim_outside_clip(
    painter: &Painter,
    grid: Rect,
    clip: Option<&Clip>,
    x: impl Fn(f64) -> f32,
    palette: &Palette,
) {
    let Some(clip) = clip else { return };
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

struct VelocityLane {
    painter: Painter,
    rect: Rect,
    gutter: Rect,
    hover_x: Option<f32>,
    hovered: Option<(StemHit, Rect, u8)>,
    held: Option<(Rect, u8)>,
    stems: Vec<Shape>,
    selected: Vec<(Rect, Color32)>,
}

impl VelocityLane {
    fn new(ui: &Ui, lane: Rect, grid: Rect, palette: &Palette, hover: bool) -> Self {
        let rect = lane.with_min_x(grid.left());
        let gutter = lane.with_max_x(grid.left());
        ui.painter().rect_filled(
            lane.with_min_y(grid.bottom()).with_max_y(lane.top()),
            0,
            palette.dark_background,
        );
        ui.painter().rect_filled(rect, 0, palette.background);
        ui.painter()
            .rect_filled(gutter, 0, palette.lighter_background);
        let hover_x = (hover && ui.rect_contains_pointer(rect))
            .then(|| ui.input(|input| input.pointer.hover_pos()))
            .flatten()
            .map(|pos| pos.x);
        Self {
            painter: ui.painter().with_clip_rect(rect),
            rect,
            gutter,
            hover_x,
            hovered: None,
            held: None,
            stems: Vec::new(),
            selected: Vec::new(),
        }
    }

    fn stem(&mut self, x: f32, velocity: u8, fill: Color32, selected: bool, held: bool) {
        let height = (self.rect.height() * f32::from(velocity) / 127.0).max(2.0);
        let rect = Rect::from_min_max(
            pos2(x, self.rect.bottom() - height),
            pos2(x + 3.0, self.rect.bottom()),
        );
        if selected {
            self.selected.push((rect, fill));
        } else {
            self.stems.push(Shape::rect_filled(rect, 0, fill));
        }
        if held {
            self.held = Some((rect, velocity));
        } else if let Some(x_pointer) = self.hover_x
            && let Some(hit) = StemHit::new(x_pointer, x, selected)
            && self.hovered.is_none_or(|(best, ..)| hit.wins(best))
        {
            self.hovered = Some((hit, rect, velocity));
        }
    }

    fn finish(self, ui: &Ui, mut font: FontId, palette: &Palette) {
        // Keep the lane's shapes together so tessellation can batch them under one clip.
        self.painter.extend(self.stems);
        for (rect, fill) in self.selected {
            self.painter
                .rect(rect, 0, fill, (1.0, palette.foreground), StrokeKind::Inside);
        }
        let highlighted = self
            .held
            .or_else(|| self.hovered.map(|(_, rect, velocity)| (rect, velocity)));
        let label = if let Some((rect, velocity)) = highlighted {
            self.painter
                .rect_stroke(rect, 0, (1.0, palette.accent), StrokeKind::Inside);
            let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
            font.size *= (self.gutter.width() - 8.0) / (7.0 * cell);
            format!("vel {velocity}")
        } else {
            "vel".into()
        };
        ui.painter().with_clip_rect(self.gutter).text(
            pos2(self.gutter.left() + 4.0, self.gutter.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            palette.foreground,
        );
    }
}

fn draw_edit_outlines(
    painter: &Painter,
    grid: Rect,
    editor: &Editor,
    preview: Option<Preview>,
    accent: Color32,
) {
    let shift = grid.min.to_vec2();
    if let Some(Preview::Box(rect)) = preview {
        painter.rect_stroke(
            rect.translate(shift).intersect(grid),
            0,
            (1.0, accent),
            StrokeKind::Inside,
        );
    }
    let (beat, pitch) = editor.cursor;
    let view = editor.view;
    let cursor = view
        .rect(beat, view.step().min(editor.range.end - beat), pitch)
        .translate(shift);
    if cursor.intersects(grid) {
        painter.rect_stroke(cursor, 0, (1.0, accent), StrokeKind::Inside);
    }
}

fn pitch_rows(rect: Rect, view: View) -> impl Iterator<Item = (u8, Rect, bool)> {
    (0..=view.top_pitch)
        .rev()
        .map(move |pitch| (pitch, rect.top() + view.y_of(pitch)))
        .take_while(move |&(_, top)| top < rect.bottom())
        .map(move |(pitch, top)| {
            let row = Rect::from_min_max(
                pos2(rect.left(), top),
                pos2(rect.right(), top + view.row_height),
            );
            (pitch, row, matches!(pitch % 12, 1 | 3 | 6 | 8 | 10))
        })
}

#[derive(Clone, Copy)]
struct ScaleGuide {
    root: u8,
    classes: PitchSet,
}

impl ScaleGuide {
    fn for_target(target: Target<'_>) -> Option<Self> {
        let scale = target.scale.filter(|_| target.kit.is_none())?;
        Some(Self {
            root: scale.root.pitch_class(),
            classes: scale.pitch_classes(),
        })
    }

    fn excludes(self, pitch: u8) -> bool {
        !self.classes.contains(pitch % 12)
    }
}

fn draw_grid_rows(
    painter: &Painter,
    grid: Rect,
    view: View,
    scale: Option<ScaleGuide>,
    palette: &Palette,
) {
    for (pitch, row, black) in pitch_rows(grid, view) {
        let shaded = scale.map_or(black, |scale| scale.excludes(pitch));
        let fill = if shaded {
            palette.dark_background
        } else {
            palette.background
        };
        let line = if scale.is_some_and(|scale| scale.root == pitch % 12) {
            palette.accent
        } else {
            palette.lighter_background
        };
        painter.rect_filled(row, 0, fill);
        painter.hline(row.x_range(), row.top(), (1.0, line));
    }
}

fn draw_keys(
    ui: &Ui,
    rows: Rect,
    gutter: Rect,
    view: View,
    palette: &Palette,
    target: Target<'_>,
    sounding: u128,
) {
    let track_colour = palette.track_colour(target.track.id());
    let keys = ui.painter().with_clip_rect(gutter);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let hover = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|pos| rows.contains(*pos));
    for (pitch, row, black) in pitch_rows(gutter, view) {
        let (key, fill) = if black {
            keys.rect_filled(row, 0, palette.lighter_background);
            (row.with_max_x(row.right() - cell), palette.dark_background)
        } else {
            (row, palette.lighter_background)
        };
        let lit = sounding & (1_u128 << pitch) != 0;
        keys.rect_filled(key, 0, if lit { track_colour } else { fill });
        keys.hline(row.x_range(), row.top(), (1.0, palette.muted));
        let hovered = hover.is_some_and(|pos| pos.y >= row.top() && pos.y < row.bottom());
        if hovered {
            keys.rect_stroke(key, 0, (1.0, palette.accent), StrokeKind::Inside);
        }
        let pad = target
            .kit
            .and_then(|kit| kit.pads().iter().find(|pad| pad.note.midi() == pitch));
        let colour = if lit {
            palette.on(track_colour)
        } else {
            palette.foreground
        };
        let at = pos2(key.left() + 4.0, row.center().y);
        if let Some(pad) = pad {
            let label = format!("{} {}", pitch_name(pitch), pad.label);
            let mut job = egui::text::LayoutJob::simple_singleline(label, font.clone(), colour);
            job.wrap = egui::text::TextWrapping::truncate_at_width((key.width() - 8.0).max(0.0));
            let galley = keys.layout_job(job);
            keys.galley(
                Align2::LEFT_CENTER.anchor_size(at, galley.size()).min,
                galley,
                colour,
            );
        } else if pitch.is_multiple_of(12) || hovered {
            keys.text(
                at,
                Align2::LEFT_CENTER,
                pitch_name(pitch),
                font.clone(),
                colour,
            );
        }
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
