//! The top status row, drawn from a session and meter snapshot.

use egui::{
    Button, Color32, FontId, Label, Layout, Rect, RichText, Role, Sense, Stroke, TextStyle, Ui,
    UiBuilder, WidgetInfo, pos2, text::LayoutJob, vec2,
};
use ff_core::{AbSide, Command, Scale};
use ff_dsp::MeterFrame;
use ff_engine::{AbStatus, Status};

use crate::{Palette, live_meters::MeterView, mixer_view::StereoMeter};

const SEPARATOR: usize = 3;
const STATE: usize = 8; // STOP or PLAY, space, REC
const LAMPS: usize = 5; // Space and four beats
const BAR_BEAT: usize = 6;
const TOTAL: usize = 15; // Space, eight digits/punctuation, " beats"
const TEMPO: usize = 10; // Space, five digits/punctuation, " BPM"
const WARNING: usize = 24;
const LIMITER: usize = SEPARATOR + 9; // "LIM -23.7"
const KEYS: usize = 7; // "KEYS C3"
const METER_WIDTH: f32 = 48.0;
const METER_HEIGHT: f32 = 10.0;

/// Draw one status row in a top panel without changing the session.
pub fn draw(ui: &mut Ui, status: &Status, meters: &MeterFrame, palette: &Palette) {
    draw_with_recording_colour(
        ui,
        status,
        MeterView::from_frame(meters),
        palette,
        palette.red,
        None,
        None,
    );
}

pub(crate) fn draw_ab(ui: &mut Ui, ab: &AbStatus, can_finish: bool) -> Option<Command> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let title = match ab.title.trim() {
            "" => "A/B",
            title => title,
        };
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(720.0) / 3.0);
            let label = ui.add(Label::new(RichText::new(title).strong()).truncate());
            label.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
        });
        let (side, switch_label) = match ab.side {
            AbSide::A => ("A/B: A", "Auditioning A; switch to B"),
            AbSide::B => ("A/B: B", "Auditioning B; switch to A"),
        };
        let switch = ui
            .add(Button::new(RichText::new(side).strong()))
            .on_hover_text("Alt+A");
        switch.widget_info(|| WidgetInfo::labeled(Role::Button, true, switch_label));
        if switch.clicked() {
            action = Some(Command::AbSwitch { side: None });
        }
        let matching = ui.add(Button::selectable(ab.loudness_match, "Match"));
        matching.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, ab.loudness_match, "Match loudness")
        });
        if matching.clicked() {
            action = Some(Command::AbMatch { on: None });
        }
        for (text, label, command) in [
            ("Keep", "Keep B", Command::AbKeep),
            ("Discard", "Discard B", Command::AbDiscard),
        ] {
            let button = ui.add_enabled(can_finish, Button::new(text));
            button.widget_info(|| WidgetInfo::labeled(Role::Button, can_finish, label));
            if button.clicked() {
                action = Some(command);
            }
        }
    });
    action
}

pub(crate) fn draw_with_recording_colour(
    ui: &mut Ui,
    status: &Status,
    meters: MeterView<'_>,
    palette: &Palette,
    recording_colour: Color32,
    keyboard_octave: Option<u8>,
    scale: Option<&Scale>,
) {
    let font = FontId::monospace(TextStyle::Body.resolve(ui.style()).size);
    let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let mut left = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(left);

    // Carve out the right readouts before deciding which left groups fit.
    let meter = take_right(&mut left, METER_WIDTH);
    let keys = take_right(
        &mut left,
        keyboard_octave.map_or(0.0, |_| cells(SEPARATOR + KEYS + 1, cell)),
    );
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
    if with_total {
        if let Some(scale) = scale {
            let root = scale.root.as_str();
            let mode = scale.mode.short();
            let count = 2 + root.len() + mode.len();
            if row.rest.width() >= cells(count, cell) {
                row.text(
                    count,
                    "scale",
                    format!(" {root} {mode}"),
                    palette.foreground,
                );
            }
        }
        row.session(status, palette);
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
    if let Some(octave) = keyboard_octave {
        row.rest = keys;
        row.separator(palette);
        row.text(
            KEYS,
            "keyboard-midi",
            format!("KEYS C{octave}"),
            palette.accent(),
        );
    }
    draw_meter(ui, meter, &meters.stereo("master"), palette);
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

    fn session(&mut self, status: &Status, palette: &Palette) {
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
            return;
        }
        self.separator(palette);
        self.text(count, "settings", settings, palette.foreground);
        if self.rest.width() >= cells(SEPARATOR + 2, self.cell) {
            self.separator(palette);
            self.project(&status.name, status.dirty, palette.foreground);
        }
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

    fn project(&self, name: &str, dirty: bool, color: Color32) {
        let slot = self.rest;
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
        self.paint_text(slot, "project", text, color);
    }

    fn text(&mut self, count: usize, id: &str, text: String, color: Color32) {
        let slot = self.take(count);
        self.paint_text(slot, id, text, color);
    }

    fn paint_text(&self, slot: Rect, id: &str, text: String, color: Color32) {
        if slot.width() <= 0.0 || text.is_empty() {
            return;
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
