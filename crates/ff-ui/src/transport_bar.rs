//! The top status row, drawn from a session and meter snapshot.

use egui::{
    Color32, FontId, Layout, Rect, Role, Sense, Stroke, TextStyle, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use ff_dsp::MeterReading;
use ff_engine::Status;

use crate::{Palette, mixer_view::StereoMeter};

const SEPARATOR: usize = 3;
const STATE: usize = 8; // STOP or PLAY, space, REC
const BAR_BEAT: usize = 6;
const TOTAL: usize = 15; // Space, eight digits/punctuation, " beats"
const TEMPO: usize = 10; // Space, five digits/punctuation, " BPM"
const WARNING: usize = 24;
const LIMITER: usize = 11; // Separator and "LIM -0.0"
const METER_WIDTH: f32 = 48.0;
const METER_HEIGHT: f32 = 10.0;

/// Draw one status row in a top panel without changing the session.
pub fn draw(ui: &mut Ui, status: &Status, meters: &MeterReading, palette: &Palette) {
    let font = FontId::monospace(TextStyle::Body.resolve(ui.style()).size);
    let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let mut left = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(left);

    // Carve out the right readouts before deciding which left groups fit.
    let meter = take_right(&mut left, METER_WIDTH);
    let core = cells(STATE + SEPARATOR + BAR_BEAT + TEMPO, cell);
    let spare = (left.width() - core).max(0.0);
    let missing = status.missing_audio.len();
    let warning_width = if missing > 0 {
        cells(SEPARATOR + WARNING, cell).min(spare)
    } else {
        0.0
    };
    let limiter_width = cells(LIMITER, cell);
    let limiter = take_right(
        &mut left,
        if spare - warning_width >= limiter_width {
            limiter_width
        } else {
            0.0
        },
    );
    let warning = take_right(&mut left, warning_width);

    let t = &status.transport;
    let bar = (t.position / 4.0).floor() + 1.0;
    let beat = t.position.rem_euclid(4.0).floor() + 1.0;
    let loop_text = if t.loop_region.on {
        let start = number(&format!("{:.2}", t.loop_region.start), 6);
        let end = number(&format!("{:.2}", t.loop_region.end), 6);
        format!("loop {start}–{end}")
    } else {
        "loop off".into()
    };
    let click = if status.click { "on " } else { "off" };
    let armed = status.armed.as_deref().unwrap_or("–");
    let settings = format!("{loop_text}  click {click}  arm {armed}");
    let settings_cells = settings.chars().count();
    let with_total = left.width() >= core + cells(TOTAL, cell);
    let with_settings =
        with_total && left.width() >= core + cells(TOTAL + SEPARATOR + settings_cells, cell);

    let mut row = Row {
        ui,
        font,
        cell,
        rest: left,
    };
    let (state, color) = if t.playing {
        ("PLAY", palette.green)
    } else {
        ("STOP", palette.accent())
    };
    row.text(4, "state", state.into(), color);
    row.take(1);
    if status.recording {
        row.text(3, "recording", "REC".into(), palette.red);
    } else {
        row.take(3);
    }
    row.separator(palette);
    row.text(
        BAR_BEAT,
        "bar",
        number(&format!("{bar:.0}.{beat:.0}"), BAR_BEAT),
        palette.accent(),
    );
    if with_total {
        let total = number(&format!("{:.2}", t.position), 8);
        row.text(TOTAL, "beats", format!(" {total} beats"), palette.accent());
    }
    let tempo = number(&format!("{:.1}", t.tempo), 5);
    row.text(TEMPO, "tempo", format!(" {tempo} BPM"), palette.foreground);
    if with_settings {
        row.separator(palette);
        row.text(settings_cells, "settings", settings, palette.foreground);
    }
    row.rest = warning;
    if missing > 0 {
        let files = if missing == 1 { "file" } else { "files" };
        row.separator(palette);
        row.text(
            WARNING,
            "warning",
            format!("missing audio: {missing} {files}"),
            palette.red,
        );
    }
    row.rest = limiter;
    if let Some(db) = meters.visible_reduction() {
        row.separator(palette);
        row.text(
            LIMITER - SEPARATOR,
            "limiter",
            format!("LIM {db:.1}"),
            palette.yellow,
        );
    }
    if meter.width() > 2.0 {
        let slot = Rect::from_center_size(meter.center(), vec2(meter.width(), METER_HEIGHT));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::default()));
        ui.shrink_clip_rect(slot);
        StereoMeter::new(Some(&meters.master))
            .draw(&mut ui, slot.size(), false, palette)
            .widget_info(|| WidgetInfo::labeled(Role::Meter, true, "Master meter"));
    }
}

struct Row<'a> {
    ui: &'a Ui,
    font: FontId,
    cell: f32,
    rest: Rect,
}

impl Row<'_> {
    fn take(&mut self, count: usize) -> Rect {
        let x = (self.rest.left() + cells(count, self.cell)).min(self.rest.right());
        let (slot, rest) = self.rest.split_left_right_at_x(x);
        self.rest = rest;
        slot
    }

    fn separator(&mut self, palette: &Palette) {
        let cell = self.cell;
        let slot = self.take(SEPARATOR);
        if slot.width() >= cells(SEPARATOR, cell) - 0.01 {
            let center = slot.center();
            self.ui.painter().with_clip_rect(slot).vline(
                center.x,
                center.y - cell * 0.6..=center.y + cell * 0.6,
                Stroke::new(1.0, palette.muted),
            );
        }
    }

    fn text(&mut self, count: usize, id: &str, text: String, color: Color32) {
        let slot = self.take(count);
        if slot.width() <= 0.0 {
            return;
        }
        let painter = self.ui.painter().with_clip_rect(slot);
        let galley = painter.layout_no_wrap(text, self.font.clone(), color);
        let pos = pos2(slot.left(), slot.center().y - galley.size().y * 0.5);
        let bounds = Rect::from_min_size(pos, galley.size()).intersect(slot);
        self.ui
            .interact(bounds, self.ui.scope_id().with(id), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text().trim()));
        painter.galley(pos, galley, color);
    }
}

fn cells(count: usize, cell: f32) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "the cell counts are single-row text lengths"
    )]
    let count = count as f32;
    count * cell
}

fn take_right(rect: &mut Rect, width: f32) -> Rect {
    let (left, slot) = rect.split_left_right_at_x((rect.right() - width).max(rect.left()));
    *rect = left;
    slot
}

fn number(text: &str, width: usize) -> String {
    let text = if text.len() > width { "…" } else { text };
    format!("{text:>width$}")
}
