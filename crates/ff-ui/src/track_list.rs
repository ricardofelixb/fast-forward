use std::sync::Arc;

use egui::{
    Align2, Color32, FontId, Label, Painter, Rect, Response, RichText, Role, Sense, TextStyle, Ui,
    WidgetInfo, pos2, text::LayoutJob, vec2,
};
use ff_core::{Command, Project, Track, TrackKind};
use ff_dsp::MeterFrame;
use ff_engine::{HumMode, HumStatus};

use crate::{
    Palette,
    live_meters::LiveMeters,
    mixer_view::{flag_cell, pan_label},
    timeline,
};

pub(crate) enum Click<'a> {
    Select(&'a str),
    Edit(Command),
    ToggleHum(&'a Track),
}

pub(crate) struct Paint<'a> {
    pub(crate) palette: &'a Palette,
    pub(crate) char_width: f32,
    pub(crate) recording: Option<&'a str>,
    pub(crate) hum: &'a HumStatus,
    pub(crate) meter_frame: &'a MeterFrame,
    pub(crate) peak_marks: &'a LiveMeters,
}

pub(crate) fn draw<'a>(
    ui: &mut Ui,
    pane: Rect,
    tracks: &'a [Arc<Track>],
    project: &Project,
    selected_id: Option<&str>,
    header: &str,
    paint: &Paint<'_>,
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
        self.background(ui, &response, id, selected, audible);
        let (labels, meter) = row.split_left_right_at_x((row.right() - 12.0).max(row.left()));
        self.peak_marks
            .draw_header(ui.painter(), meter, self.meter_frame, id, palette);
        let columns = Columns::new(
            labels,
            ui.text_style_height(&TextStyle::Monospace),
            self.char_width,
        );
        let dim = if audible { 1.0 } else { 0.5 };
        let full_text = ui.painter().with_clip_rect(row);
        let mut text = full_text.clone();
        text.multiply_opacity(dim);
        let font = TextStyle::Monospace.resolve(ui.style());
        let fg = palette.foreground;
        if recording && columns.mark.is_positive() {
            let square = Rect::from_center_size(columns.mark.center(), vec2(6.0, 6.0));
            ui.painter()
                .with_clip_rect(columns.mark)
                .rect_filled(square, 0, palette.red);
        } else {
            paint_text(
                &text,
                columns.mark,
                &font,
                mark.trim(),
                fg,
                Align2::CENTER_CENTER,
            );
        }
        for (rect, value, color, align) in [
            (columns.id, id, fg, Align2::LEFT_CENTER),
            (columns.name, name, fg, Align2::LEFT_CENTER),
            (
                columns.instrument,
                instrument,
                palette.dark_foreground,
                Align2::LEFT_CENTER,
            ),
        ] {
            paint_text(&text, rect, &font, value, color, align);
        }
        let automated = track
            .automation()
            .iter()
            .any(|lane| lane.target() == "volume" && lane.enabled());
        let (volume_text, volume_color) = if automated {
            (&full_text, palette.red)
        } else {
            (&text, fg)
        };
        paint_text(
            volume_text,
            columns.volume,
            &font,
            &volume,
            volume_color,
            Align2::RIGHT_CENTER,
        );
        paint_text(&text, columns.pan, &font, &pan, fg, Align2::RIGHT_CENTER);
        let hum =
            track.kind() == TrackKind::Notes && self.hum_cell(ui, &response, columns.hum, id, dim);
        self.flag_click(ui, &response, &columns, track, dim)
            .map(Click::Edit)
            .or_else(|| hum.then_some(Click::ToggleHum(track)))
            .or_else(|| response.clicked().then_some(Click::Select(id)))
    }

    fn hum_cell(&self, ui: &Ui, row: &Response, rect: Rect, id: &str, dim: f32) -> bool {
        if !rect.is_positive() {
            return false;
        }
        let mode = if self.hum.track.as_deref() == Some(id) {
            self.hum.mode
        } else {
            HumMode::Off
        };
        let (state, letter, fill, action) = match mode {
            HumMode::Off => ("Off", "H", None, "Enable"),
            HumMode::Active => ("Listening", "H", Some(self.palette.green), "Disable"),
            HumMode::Lost => ("Lost", "H!", Some(self.palette.red), "Retry"),
        };
        let response = ui
            .interact(rect, row.id.with("hum"), Sense::click())
            .on_hover_text(format!("Hum to MIDI: {state}. {action}"));
        flag_cell(
            ui,
            &response,
            letter,
            &format!("Hum {id}: {state}"),
            fill,
            self.palette,
            dim,
        )
    }

    fn flag_click(
        &self,
        ui: &Ui,
        row: &Response,
        columns: &Columns,
        track: &Track,
        dim: f32,
    ) -> Option<Command> {
        let palette = self.palette;
        let id = track.id();
        let flag = |rect: Rect, verb, letter, fill| {
            rect.is_positive()
                && flag_cell(
                    ui,
                    &ui.interact(rect, row.id.with(verb), Sense::click()),
                    letter,
                    &format!("{verb} {id}"),
                    fill,
                    palette,
                    dim,
                )
        };
        let mute = flag(
            columns.mute,
            "mute",
            "M",
            track.muted().then_some(palette.yellow),
        );
        let solo = flag(
            columns.solo,
            "solo",
            "S",
            track.soloed().then_some(palette.green),
        );
        if mute {
            Some(Command::TrackMute {
                track: id.into(),
                on: None,
            })
        } else {
            solo.then(|| Command::TrackSolo {
                track: id.into(),
                on: None,
            })
        }
    }

    fn background(&self, ui: &Ui, response: &Response, id: &str, selected: bool, audible: bool) {
        let row = response.rect;
        let palette = self.palette;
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
    }
}

struct Columns {
    mark: Rect,
    id: Rect,
    name: Rect,
    instrument: Rect,
    volume: Rect,
    pan: Rect,
    hum: Rect,
    mute: Rect,
    solo: Rect,
}

impl Columns {
    fn new(row: Rect, line_height: f32, cell: f32) -> Self {
        let body = row.shrink2(vec2(8.0, 0.0));
        let height = line_height.min(body.height() / 2.0);
        let left = body.left();
        let right = body.right();
        let middle = body.center().y;
        let top =
            |a, b| Rect::from_min_max(pos2(a, middle - height), pos2(b, middle)).intersect(body);
        let bottom =
            |a, b| Rect::from_min_max(pos2(a, middle), pos2(b, middle + height)).intersect(body);
        let start = left + cell;
        let name = start + 4.0 * cell;
        let mute = right - 6.0 * cell;
        let hum = mute - 3.0 * cell;
        let volume = right - 13.0 * cell;
        let pan = right - 5.0 * cell;
        Self {
            mark: top(left, start),
            id: top(start, name),
            name: top(name, hum - cell),
            instrument: bottom(start, volume - cell),
            volume: bottom(volume, pan),
            pan: bottom(pan, right),
            hum: top(hum, hum + 2.0 * cell),
            mute: top(mute, mute + 2.0 * cell),
            solo: top(right - 3.0 * cell, right - cell),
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
