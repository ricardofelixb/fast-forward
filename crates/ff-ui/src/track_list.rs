use std::sync::Arc;

use egui::{
    Align2, Color32, FontId, Label, Painter, Rect, RichText, Role, Sense, TextStyle, Ui,
    WidgetInfo, pos2, text::LayoutJob, vec2,
};
use ff_core::{Command, Project, Track, TrackKind};

use crate::{
    Palette,
    mixer_view::{flag_cell, pan_label},
    timeline,
};

pub(crate) enum Click<'a> {
    Select(&'a str),
    Edit(Command),
}

pub(crate) struct Paint<'a> {
    pub(crate) palette: &'a Palette,
    pub(crate) char_width: f32,
    pub(crate) recording: Option<&'a str>,
}

pub(crate) fn draw<'a>(
    ui: &mut Ui,
    pane: Rect,
    tracks: &'a [Arc<Track>],
    project: &Project,
    selected_id: Option<&str>,
    header: &str,
    paint: Paint<'_>,
) -> Option<Click<'a>> {
    let row_height = ui.spacing().interact_size.y;
    ui.put(
        timeline::row(pane, row_height, 0),
        Label::new(header).truncate(),
    );
    if project.tracks().is_empty() {
        ui.put(
            timeline::row(pane, row_height, 1),
            Label::new(RichText::new("A adds a track").color(paint.palette.dark_foreground))
                .truncate(),
        );
    }
    let mut clicked = None;
    for (index, track) in tracks.iter().enumerate() {
        let row = timeline::row(pane, row_height, index + 1);
        if let Some(click) = paint.row(
            ui,
            row,
            track,
            selected_id == Some(track.id()),
            project.audible(track),
        ) {
            clicked = Some(click);
        }
    }
    clicked
}

impl Paint<'_> {
    fn row<'a>(
        &self,
        ui: &Ui,
        row: Rect,
        track: &'a Track,
        selected: bool,
        audible: bool,
    ) -> Option<Click<'a>> {
        let palette = self.palette;
        let id = track.id();
        let recording = self.recording == Some(id);
        let mark = if selected || recording { ">" } else { " " };
        let name = if track.name() == id { "" } else { track.name() };
        let instrument = match track.kind() {
            TrackKind::Notes => track.patch(),
            TrackKind::Audio => "audio",
        };
        let volume = format!("{:+.1} dB", track.volume_db());
        let pan = pan_label(track.pan());
        let response = ui.interact(
            row,
            ui.scope_id().with(("track header", id)),
            Sense::click(),
        );
        response.widget_info(|| {
            let separator = if name.is_empty() { "" } else { " " };
            let mute = if track.muted() { " M" } else { "" };
            let solo = if track.soloed() { " S" } else { "" };
            WidgetInfo::selected(
                Role::Button,
                response.enabled(),
                selected,
                format!("{mark} {id}{separator}{name}  {instrument}  {volume}  {pan}{mute}{solo}"),
            )
        });
        if selected || response.contains_pointer() && response.enabled() {
            let fill = if selected {
                palette.selection
            } else {
                palette.lighter_background
            };
            ui.painter().rect_filled(row, 0, fill);
        }
        let stripe = Rect::from_min_max(
            pos2(row.left(), row.top() + 1.0),
            pos2(row.left() + 3.0, row.bottom() - 1.0),
        )
        .intersect(row);
        if stripe.is_positive() {
            let colour = palette.track_colour(id);
            let fill = if audible {
                colour
            } else {
                palette.mix(colour, 0.4)
            };
            ui.painter().rect_filled(stripe, 0, fill);
        }

        let body = row.shrink2(vec2(8.0, 0.0));
        let font = TextStyle::Monospace.resolve(ui.style());
        let height = ui
            .text_style_height(&TextStyle::Monospace)
            .min(body.height() / 2.0);
        let cell = self.char_width;
        let left = body.left();
        let right = body.right();
        let middle = body.center().y;
        let top =
            |a, b| Rect::from_min_max(pos2(a, middle - height), pos2(b, middle)).intersect(body);
        let bottom =
            |a, b| Rect::from_min_max(pos2(a, middle), pos2(b, middle + height)).intersect(body);
        let dim = if audible { 1.0 } else { 0.5 };
        let mut text = ui.painter().with_clip_rect(row);
        text.multiply_opacity(dim);
        let start = left + cell;
        let name_start = start + 4.0 * cell;
        let mute_start = right - 6.0 * cell;
        let volume_start = right - 13.0 * cell;
        let pan_start = right - 5.0 * cell;
        let fg = palette.foreground;
        let mark_rect = top(left, start);
        if recording && mark_rect.is_positive() {
            let square = Rect::from_center_size(mark_rect.center(), vec2(6.0, 6.0));
            ui.painter()
                .with_clip_rect(mark_rect)
                .rect_filled(square, 0, palette.red);
        } else {
            paint_text(
                &text,
                mark_rect,
                &font,
                mark.trim(),
                fg,
                Align2::CENTER_CENTER,
            );
        }
        paint_text(
            &text,
            top(start, name_start),
            &font,
            id,
            fg,
            Align2::LEFT_CENTER,
        );
        paint_text(
            &text,
            top(name_start, mute_start - cell),
            &font,
            name,
            fg,
            Align2::LEFT_CENTER,
        );
        paint_text(
            &text,
            bottom(start, volume_start - cell),
            &font,
            instrument,
            palette.dark_foreground,
            Align2::LEFT_CENTER,
        );
        paint_text(
            &text,
            bottom(volume_start, pan_start),
            &font,
            &volume,
            fg,
            Align2::RIGHT_CENTER,
        );
        paint_text(
            &text,
            bottom(pan_start, right),
            &font,
            &pan,
            fg,
            Align2::RIGHT_CENTER,
        );
        let flag = |rect: Rect, verb, letter, fill| {
            rect.is_positive()
                && flag_cell(
                    ui,
                    &ui.interact(rect, response.id.with(verb), Sense::click()),
                    letter,
                    &format!("{verb} {id}"),
                    fill,
                    palette,
                    dim,
                )
        };
        let mute = flag(
            top(mute_start, mute_start + 2.0 * cell),
            "mute",
            "M",
            track.muted().then_some(palette.yellow),
        );
        let solo = flag(
            top(right - 3.0 * cell, right - cell),
            "solo",
            "S",
            track.soloed().then_some(palette.green),
        );
        if mute {
            Some(Click::Edit(Command::TrackMute {
                track: id.into(),
                on: None,
            }))
        } else if solo {
            Some(Click::Edit(Command::TrackSolo {
                track: id.into(),
                on: None,
            }))
        } else {
            response.clicked().then_some(Click::Select(id))
        }
    }
}

fn paint_text(
    painter: &Painter,
    rect: Rect,
    font: &FontId,
    text: &str,
    color: Color32,
    align: Align2,
) {
    if !rect.is_positive() || text.is_empty() {
        return;
    }
    let mut job = LayoutJob::simple_singleline(text.into(), font.clone(), Color32::PLACEHOLDER);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.fonts_mut(|fonts| fonts.layout_job(job));
    let pos = align.align_size_within_rect(galley.size(), rect).min;
    // The glyph mesh can extend a fraction of a point past its advance.
    painter
        .with_clip_rect(rect.expand(1.0))
        .galley(pos, galley, color);
}
