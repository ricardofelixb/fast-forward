use std::ops::Range;

use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Key, Label, Painter, PointerButton, Rect, Response,
    RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, WidgetInfo,
    pos2, text::LayoutJob, vec2,
};
use ff_core::{Command, PAN, Project, Track, TrackKind, VOLUME};
use ff_dsp::MeterFrame;
use ff_engine::{HumMode, HumStatus};

use crate::{
    Palette,
    live_meters::LiveMeters,
    mixer_view::{Control, Strip, flag_cell, pan_label},
    patch_panel::{
        Edit,
        pill::{PillOutcome, PillReset, PillScale, PillState},
        return_effects::Bus,
    },
    theme::show_focus,
    timeline::view::Rows,
};

pub(crate) enum Click<'a> {
    Select(&'a str),
    SelectBus { bus: Bus<'a>, inspect: bool },
    Edit(Command),
    Prompt(Edit),
    ToggleHum(&'a Track),
}

#[derive(Clone, Copy)]
pub(crate) struct BusRows {
    returns: Rect,
    master: Rect,
    row_height: f32,
}

impl BusRows {
    pub(crate) fn new(list: Rect, preferred: f32, returns: usize) -> Self {
        let row_height = preferred.min(list.height() / 3.0);
        let master_top = list.bottom() - row_height;
        // Large return banks scroll separately so they can't crowd out the tracks or master.
        let returns_height = (returns as f32 * row_height).min(list.height() / 2.0 - row_height);
        Self {
            returns: list
                .with_min_y(master_top - returns_height)
                .with_max_y(master_top),
            master: list.with_min_y(master_top),
            row_height,
        }
    }

    pub(crate) fn top(&self) -> f32 {
        self.returns.top()
    }
}

pub(crate) struct Paint<'a> {
    pub(crate) rows: Rows,
    pub(crate) palette: &'a Palette,
    pub(crate) char_width: f32,
    pub(crate) interactive: bool,
    pub(crate) pills: &'a mut PillState,
    pub(crate) generation: u64,
    pub(crate) recording: Option<&'a str>,
    pub(crate) hum: &'a HumStatus,
    pub(crate) meter_frame: &'a MeterFrame,
    pub(crate) peak_marks: &'a LiveMeters,
}

pub(crate) fn draw<'a>(
    ui: &mut Ui,
    pane: Rect,
    visible: Range<usize>,
    project: &'a Project,
    selected_id: Option<&str>,
    header: &str,
    paint: &mut Paint<'_>,
) -> Option<Click<'a>> {
    ui.put(paint.rows.ruler(pane), Label::new(header).truncate());
    if project.tracks().is_empty() {
        ui.put(
            paint.rows.lane(pane, 0),
            Label::new(RichText::new("A adds a track").color(paint.palette.dark_foreground))
                .truncate(),
        );
    }
    let mut clicked = None;
    for (index, track) in project.tracks()[visible.clone()].iter().enumerate() {
        let row = paint.rows.lane(pane, index);
        clicked = paint
            .row(
                ui,
                row,
                track,
                selected_id == Some(track.id()),
                project.audible(track),
            )
            .or(clicked);
    }
    track_drop(ui, pane, visible, project, paint)
        .map(Click::Edit)
        .or(clicked)
}

fn header_id(ui: &Ui, track: &Track) -> Id {
    ui.scope_id().with(("track header", track.key()))
}

fn track_drop(
    ui: &Ui,
    pane: Rect,
    visible: Range<usize>,
    project: &Project,
    paint: &Paint<'_>,
) -> Option<Command> {
    let (point, held, released, escape) = ui.input(|input| {
        (
            input.pointer.interact_pos(),
            input.pointer.primary_down(),
            input.pointer.primary_released(),
            input.key_pressed(Key::Escape),
        )
    });
    if !paint.interactive || !(held || released) {
        return None;
    }
    let context = ui.ctx();
    let dragged = if released {
        context.drag_stopped_id()
    } else {
        context.dragged_id()
    }?;
    // Keep the source even if it has scrolled out of view during the drag.
    let from = project
        .tracks()
        .iter()
        .position(|track| header_id(ui, track) == dragged)?;
    if escape {
        context.stop_dragging();
        return None;
    }
    context.set_cursor_icon(CursorIcon::Grabbing);
    let point = point.filter(|point| pane.contains(*point))?;
    let count = visible.len();
    let gap = (0..count)
        .find(|&i| point.y < paint.rows.lane(pane, i).center().y)
        .unwrap_or(count);
    let slot = visible.start + gap;
    // The final position counts the gap after taking the source out.
    let to = slot - usize::from(slot > from);
    if to == from {
        return None;
    }
    if released {
        return Some(Command::TrackMove {
            track: project.tracks()[from].id().to_owned(),
            position: to + 1,
        });
    }
    let y = paint.rows.lane(pane, gap).top().min(pane.bottom() - 1.0);
    ui.painter()
        .hline(pane.x_range(), y, Stroke::new(2.0, paint.palette.blue));
    None
}

impl Paint<'_> {
    pub(crate) fn buses<'a>(
        &mut self,
        ui: &mut Ui,
        rows: BusRows,
        project: &'a Project,
        selected: &str,
    ) -> Option<Click<'a>> {
        let mut click = None;
        if rows.returns.is_positive() {
            let mut returns = ui.new_child(UiBuilder::new().max_rect(rows.returns));
            returns.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical()
                .id_salt("pinned returns")
                .max_height(rows.returns.height())
                .auto_shrink([false, false])
                .show_rows(
                    &mut returns,
                    rows.row_height,
                    project.returns().len(),
                    |ui, range| {
                        for ret in &project.returns()[range] {
                            let (_, rect) =
                                ui.allocate_space(vec2(ui.available_width(), rows.row_height));
                            if let Some(chosen) = self.bus(ui, rect, Bus::Return(ret), selected) {
                                click = Some(chosen);
                            }
                        }
                    },
                );
        }
        ui.painter().hline(
            rows.master.x_range(),
            rows.top(),
            Stroke::new(1.0, self.palette.selection),
        );
        self.bus(ui, rows.master, Bus::Master(project.master()), selected)
            .or(click)
    }

    fn bus<'a>(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        bus: Bus<'a>,
        selected: &str,
    ) -> Option<Click<'a>> {
        let id = bus.id();
        let selected = id == selected;
        let (strip, title, detail, volume, pan, muted) = match bus {
            Bus::Return(ret) => (
                Strip::Return(ret),
                format!("{id} {}", ret.name()),
                "Return",
                ret.volume_db(),
                pan_label(ret.pan()),
                ret.muted(),
            ),
            Bus::Master(master) => (
                Strip::Master(master),
                "Master".into(),
                if master.limiter {
                    "Limiter on"
                } else {
                    "Limiter off"
                },
                master.volume_db,
                String::new(),
                false,
            ),
        };
        let volume = volume_label(volume);
        let response = ui.interact(row, ui.scope_id().with(("bus header", id)), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::Button,
                response.enabled(),
                selected,
                format!(
                    "{title}  {volume}  {detail} {pan}{}",
                    if muted { " M" } else { "" }
                )
                .trim_end(),
            )
        });
        self.background(ui, &response, id, selected, !muted);
        let columns = self.columns(ui, row, id);
        let font = TextStyle::Monospace.resolve(ui.style());
        let mut text = ui.painter().with_clip_rect(row);
        if muted {
            text.multiply_opacity(0.5);
        }
        let fg = self.palette.foreground;
        let name_rect = columns.id.union(columns.name);
        for (rect, value, color, align) in [
            (
                columns.mark,
                if selected { ">" } else { "" },
                fg,
                Align2::CENTER_CENTER,
            ),
            (name_rect, title.as_str(), fg, Align2::LEFT_CENTER),
            (
                columns.instrument,
                detail,
                self.palette.dark_foreground,
                Align2::LEFT_CENTER,
            ),
        ] {
            paint_text(&text, rect, &font, value, color, align);
        }
        let pills = self.value_pills(ui, &columns, strip, if muted { 0.5 } else { 1.0 }, false);
        let on_name = matches!(bus, Bus::Return(_)) && clicked_in(&response, name_rect);
        pills.or_else(|| {
            if on_name && response.double_clicked_by(PointerButton::Primary) {
                Some(self.rename("return", id))
            } else {
                // Keep a return name under the pointer between the two clicks of a rename.
                response.clicked().then_some(Click::SelectBus {
                    bus,
                    inspect: !on_name,
                })
            }
        })
    }

    fn row<'a>(
        &mut self,
        ui: &mut Ui,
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
            TrackKind::Notes => track.patch().unwrap_or("CLAP"),
            TrackKind::Audio => "audio",
        };
        let volume = volume_label(track.volume_db());
        let pan = pan_label(track.pan());
        let response = ui.interact(
            row,
            header_id(ui, track),
            if self.interactive {
                Sense::click_and_drag()
            } else {
                Sense::click()
            },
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
        let columns = self.columns(ui, row, id);
        let dim = if audible { 1.0 } else { 0.5 };
        let mut text = ui.painter().with_clip_rect(row);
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
        let pills = self.value_pills(ui, &columns, Strip::Track(track), dim, automated);
        let hum =
            track.kind() == TrackKind::Notes && self.hum_cell(ui, &response, columns.hum, id, dim);
        self.flag_click(ui, &response, &columns, track, dim)
            .map(Click::Edit)
            .or_else(|| hum.then_some(Click::ToggleHum(track)))
            .or(pills)
            .or_else(|| {
                if response.double_clicked_by(PointerButton::Primary)
                    && clicked_in(&response, columns.id.union(columns.name))
                {
                    Some(self.rename("track", id))
                } else {
                    response.clicked().then_some(Click::Select(id))
                }
            })
    }

    fn value_pills<'a>(
        &mut self,
        ui: &mut Ui,
        columns: &Columns,
        strip: Strip<'_>,
        dim: f32,
        automated: bool,
    ) -> Option<Click<'a>> {
        let disabled;
        let input: &Ui = if self.interactive {
            ui
        } else {
            disabled = ui.new_child(UiBuilder::new().disabled());
            &disabled
        };
        let font = TextStyle::Monospace.resolve(ui.style());
        let mut click = None;
        let volume: fn(f64) -> String = volume_label;
        for (control, rect, name, range, scale, format) in [
            (
                Control::Volume,
                columns.volume,
                "Volume",
                VOLUME,
                PillScale::linear(0.5, 0.1),
                volume,
            ),
            (
                Control::Pan,
                columns.pan,
                "Pan",
                PAN,
                PillScale::linear(0.05, 0.01),
                pan_label,
            ),
        ] {
            let rect = rect.shrink2(vec2(1.0, 0.0));
            if !rect.is_positive() {
                continue;
            }
            let Some(current) = control.value(strip) else {
                continue;
            };
            let id = strip.id();
            let widget = ui.scope_id().with(("sidebar pill", id, name));
            let (response, shown, outcome) = self
                .pills
                .interact(input, rect, widget, current, range, scale);
            response.widget_info(|| {
                WidgetInfo::slider(response.enabled(), shown, format!("{name} {id}"))
            });
            let palette = self.palette;
            let fill = if response.hovered() || response.dragged() {
                palette.lighter_background
            } else {
                palette.dark_background
            };
            let mut painter = ui.painter().with_clip_rect(rect);
            painter.multiply_opacity(dim);
            painter.rect(
                rect,
                0.0,
                fill,
                Stroke::new(1.0, palette.muted),
                StrokeKind::Inside,
            );
            let automated_volume = automated && matches!(control, Control::Volume);
            let text_painter = if automated_volume {
                ui.painter()
            } else {
                &painter
            };
            let color = if automated_volume {
                palette.red
            } else {
                palette.foreground
            };
            paint_text(
                text_painter,
                rect.shrink2(vec2(2.0, 0.0)),
                &font,
                &format(shown),
                color,
                Align2::RIGHT_CENTER,
            );
            show_focus(ui, &response);

            let edit = match outcome {
                PillOutcome::None => None,
                PillOutcome::Commit(value) => control.command(strip, Some(value)).map(Click::Edit),
                prompt => control.command(strip, None).map(|command| {
                    let name = command.spec().name;
                    let prefix = if matches!(strip, Strip::Master(_)) {
                        name.to_owned()
                    } else {
                        format!("{name} {id}")
                    };
                    let reset = if let PillOutcome::Prompt { rect, pos, time } = prompt {
                        Some(PillReset {
                            rect,
                            pos,
                            time,
                            command: Some(command),
                            generation: Some(self.generation),
                            second_down: false,
                        })
                    } else {
                        None
                    };
                    Click::Prompt(Edit::Prompt {
                        prefix,
                        value: Some(current.to_string()),
                        generation: Some(self.generation),
                        reset,
                    })
                }),
            };
            click = edit.or(click);
        }
        click
    }

    fn rename<'a>(&self, target: &str, id: &str) -> Click<'a> {
        Click::Prompt(Edit::Prompt {
            prefix: format!("{target} rename {id}"),
            value: None,
            generation: Some(self.generation),
            reset: None,
        })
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

    fn columns(&self, ui: &Ui, row: Rect, id: &str) -> Columns {
        let (labels, meter) = row.split_left_right_at_x((row.right() - 12.0).max(row.left()));
        self.peak_marks
            .draw_header(ui.painter(), meter, self.meter_frame, id, self.palette);
        Columns::new(
            labels,
            ui.text_style_height(&TextStyle::Monospace),
            self.char_width,
        )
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
            pos2(row.left() + 5.0, row.bottom() - 1.0),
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
        ui.painter().hline(
            row.x_range(),
            row.bottom() - 0.5,
            Stroke::new(1.0, palette.lighter_background),
        );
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
        let volume = right - 14.0 * cell;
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

fn clicked_in(response: &Response, rect: Rect) -> bool {
    response.clicked_by(PointerButton::Primary)
        && response
            .interact_pointer_pos()
            .is_some_and(|pos| rect.contains(pos))
}

fn volume_label(db: f64) -> String {
    if (db * 10.0).round() == 0.0 {
        "0.0 dB".into()
    } else {
        format!("{db:+.1} dB")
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
