//! The top status row, drawn from a session and meter snapshot.

use egui::{
    Button, Color32, FontId, Layout, Rect, RichText, Role, Sense, Stroke, TextStyle, Ui, UiBuilder,
    WidgetInfo, pos2, text::LayoutJob, vec2,
};
use ff_dsp::MeterFrame;
use ff_engine::Status;

use crate::{Palette, live_meters::MeterView, mixer_view::StereoMeter};

const SEPARATOR: usize = 3;
const STATE: usize = 8; // STOP or PLAY, space, REC
const LAMPS: usize = 5; // Space and four beats
const BAR_BEAT: usize = 6;
const TOTAL: usize = 15; // Space, eight digits/punctuation, " beats"
const TEMPO: usize = 10; // Space, five digits/punctuation, " BPM"
const WARNING: usize = 24;
const LIMITER: usize = SEPARATOR + 9; // "LIM -23.7"
const BUTTON_CELLS: usize = 6;
const FILE_CELLS: usize = 2 * BUTTON_CELLS + 2;
const MIN_PROJECT_CELLS: usize = 5;
const METER_WIDTH: f32 = 48.0;
const METER_HEIGHT: f32 = 10.0;

#[derive(Clone, Copy, Debug)]
pub(crate) enum FileAction {
    Open,
    Save,
}

/// Draw one status row in a top panel without changing the session.
pub fn draw(ui: &mut Ui, status: &Status, meters: &MeterFrame, palette: &Palette) {
    draw_with_recording_colour(
        ui,
        status,
        MeterView::from_frame(meters),
        palette,
        palette.red,
        true,
    );
}

pub(crate) fn draw_with_recording_colour(
    ui: &mut Ui,
    status: &Status,
    meters: MeterView<'_>,
    palette: &Palette,
    recording_colour: Color32,
    file_actions_enabled: bool,
) -> Option<FileAction> {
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
    let lamp_width = cells(LAMPS, cell);
    let with_lamps = spare - warning_width >= lamp_width;
    let core = core + if with_lamps { lamp_width } else { 0.0 };
    let limiter_width = cells(LIMITER, cell);
    let with_limiter = left.width() - core - warning_width >= limiter_width;
    let limiter = take_right(&mut left, if with_limiter { limiter_width } else { 0.0 });
    let warning = take_right(&mut left, warning_width);

    let with_total = left.width() >= core + cells(TOTAL, cell);
    let mut row = Row {
        ui,
        font,
        cell,
        rest: left,
    };
    row.transport(status, with_lamps, with_total, palette, recording_colour);
    let action = with_total
        .then(|| row.session(status, palette, file_actions_enabled))
        .flatten();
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
    draw_meter(ui, meter, &meters.stereo("master"), palette);
    action
}

fn draw_meter(ui: &mut Ui, meter: Rect, stereo: &StereoMeter, palette: &Palette) {
    if meter.width() <= 2.0 {
        return;
    }
    let slot = Rect::from_center_size(meter.center(), vec2(meter.width(), METER_HEIGHT));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::default()));
    ui.shrink_clip_rect(slot);
    stereo
        .draw(&mut ui, slot.size(), false, palette)
        .widget_info(|| WidgetInfo::labeled(Role::Meter, true, "Master meter"));
}

struct Row<'a> {
    ui: &'a mut Ui,
    font: FontId,
    cell: f32,
    rest: Rect,
}

impl Row<'_> {
    fn transport(
        &mut self,
        status: &Status,
        with_lamps: bool,
        with_total: bool,
        palette: &Palette,
        recording_colour: Color32,
    ) {
        let t = &status.transport;
        let (state, color) = if t.playing {
            ("PLAY", palette.green)
        } else {
            ("STOP", palette.accent())
        };
        self.text(4, "state", state.into(), color);
        self.take(1);
        if status.recording {
            self.text(3, "recording", "REC".into(), recording_colour);
        } else {
            self.take(3);
        }
        let bar = (t.position / 4.0).floor() + 1.0;
        let beat = t.position.rem_euclid(4.0).floor() + 1.0;
        if with_lamps {
            self.lamps(beat, status, palette);
        }
        self.separator(palette);
        self.text(
            BAR_BEAT,
            "bar",
            number(&format!("{bar:.0}.{beat:.0}"), BAR_BEAT),
            palette.accent(),
        );
        if with_total {
            let total = number(&format!("{:.2}", t.position), 8);
            self.text(TOTAL, "beats", format!(" {total} beats"), palette.accent());
        }
        let tempo = number(&format!("{:.1}", t.tempo), 5);
        self.text(TEMPO, "tempo", format!(" {tempo} BPM"), palette.foreground);
    }

    fn session(
        &mut self,
        status: &Status,
        palette: &Palette,
        file_actions_enabled: bool,
    ) -> Option<FileAction> {
        let loop_region = status.transport.loop_region;
        let loop_text = if loop_region.on {
            let start = number(&format!("{:.2}", loop_region.start), 6);
            let end = number(&format!("{:.2}", loop_region.end), 6);
            format!("loop {start}–{end}")
        } else {
            "loop off".into()
        };
        let click = if status.click { "on " } else { "off" };
        let armed = status.armed.as_deref().unwrap_or("–");
        let settings = format!("{loop_text}  click {click}  arm {armed}");
        let count = settings.chars().count();
        if self.rest.width() < cells(SEPARATOR + count, self.cell) {
            return None;
        }
        self.separator(palette);
        self.text(count, "settings", settings, palette.foreground);
        if self.rest.width() < cells(SEPARATOR + 2, self.cell) {
            return None;
        }
        self.separator(palette);
        let with_buttons = self.rest.width() >= cells(MIN_PROJECT_CELLS + FILE_CELLS, self.cell);
        let reserved = if with_buttons {
            cells(FILE_CELLS, self.cell)
        } else {
            0.0
        };
        let project_end = self.project(&status.name, status.dirty, palette.foreground, reserved);
        if !with_buttons {
            return None;
        }
        self.rest.min.x = project_end;
        let mut clicked = None;
        for (label, shortcut, action) in [
            ("Open", "Ctrl+O", FileAction::Open),
            ("Save", "Ctrl+S", FileAction::Save),
        ] {
            self.take(1);
            let slot = self.take(BUTTON_CELLS);
            if self.file_button(slot, label, shortcut, file_actions_enabled) {
                clicked = Some(action);
            }
        }
        clicked
    }

    fn file_button(&mut self, slot: Rect, label: &str, shortcut: &str, enabled: bool) -> bool {
        let builder = UiBuilder::new().max_rect(slot);
        let builder = if enabled { builder } else { builder.disabled() };
        self.ui
            .new_child(builder)
            .put(
                slot,
                Button::new(RichText::new(label).font(self.font.clone()))
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
            .on_hover_text(shortcut)
            .clicked()
    }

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

    fn lamps(&mut self, beat: f64, status: &Status, palette: &Palette) {
        self.take(1);
        let side = self.cell * 0.75;
        for index in 1..=4 {
            let slot = self.take(1);
            let color = if status.transport.playing && (f64::from(index) - beat).abs() < 0.5 {
                if status.recording {
                    palette.red
                } else {
                    palette.green
                }
            } else {
                palette.selection
            };
            let square = Rect::from_center_size(slot.center(), vec2(side, side));
            self.ui
                .painter()
                .with_clip_rect(slot)
                .rect_filled(square, 0, color);
        }
    }

    fn project(&self, name: &str, dirty: bool, color: Color32, reserved: f32) -> f32 {
        let mut slot = self.rest;
        slot.max.x -= reserved;
        let suffix = if dirty { "*" } else { "" };
        let width = slot.width() - if dirty { self.cell } else { 0.0 };
        let mut job = LayoutJob::simple_singleline(name.into(), self.font.clone(), color);
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = self.ui.fonts_mut(|fonts| fonts.layout_job(job));
        // Use the glyphs that fit, including egui's ellipsis, before appending the mark.
        let prefix = galley
            .rows
            .first()
            .map_or_else(String::new, |row| row.text());
        let text = format!("{prefix}{suffix}");
        self.paint_text(slot, "project", text, color)
    }

    fn text(&mut self, count: usize, id: &str, text: String, color: Color32) {
        let slot = self.take(count);
        self.paint_text(slot, id, text, color);
    }

    fn paint_text(&self, slot: Rect, id: &str, text: String, color: Color32) -> f32 {
        if slot.width() <= 0.0 || text.is_empty() {
            return slot.left();
        }
        let painter = self.ui.painter().with_clip_rect(slot);
        let job = LayoutJob::simple_singleline(text, self.font.clone(), color);
        let galley = self.ui.fonts_mut(|fonts| fonts.layout_job(job));
        let pos = pos2(slot.left(), slot.center().y - galley.size().y * 0.5);
        let bounds = Rect::from_min_size(pos, galley.size()).intersect(slot);
        self.ui
            .interact(bounds, self.ui.scope_id().with(id), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text().trim()));
        painter.galley(pos, galley, color);
        bounds.right()
    }
}

fn cells(count: usize, cell: f32) -> f32 {
    count as f32 * cell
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
