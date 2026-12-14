use egui::{
    Align, Color32, Context, Frame, Grid, Id, Label, Layout, Margin, Modal, RichText, ScrollArea,
    Separator, TextStyle, Ui, vec2,
};

use super::{
    AUTOMATION_KEYS, AUTOMATION_MODE_KEYS, Action, HUM_KEY, HelpRow, KEYBOARD_MIDI_KEY, KEYS,
    MIXER_KEYS, PATCH_KEYS, PICKER_KEYS, SETTINGS_KEY, TIMELINE_KEYS, TRACK_KEYS,
};

const TIMELINE_POINTER: &[HelpRow] = &[
    ("Lane click", "Select; seek only when stopped"),
    ("Ruler click", "Seek to bar under pointer"),
    ("Shift+click clip", "Add or remove clip from selection"),
    ("Ctrl+C / X", "Copy / cut selected clips"),
    ("Ctrl+V", "Paste clips at the playhead"),
    ("Drag title strip", "Move clip; Alt duplicates"),
    ("Drag clip body", "Select time range (Alt free)"),
    ("Ctrl+drag", "Snap clip edits to beats"),
    (
        "Wheel (vertical/horizontal)",
        "Tracks / bars; Shift pans time",
    ),
    ("Ctrl+wheel", "Zoom time at pointer"),
    ("Alt+wheel", "Zoom track height"),
];

const AUTOMATION_POINTER: &[HelpRow] = &[
    ("Envelope click", "Add point"),
    ("Point drag", "Move point; Ctrl snaps to beats"),
    ("Point right-click", "Remove point"),
];

const ROLL_KEYS: &[HelpRow] = &[
    ("Arrows", "Move cell cursor"),
    ("Page Up/Down", "Move cursor an octave"),
    ("Enter", "Add or select note"),
    ("Shift+Arrows", "Move selected notes"),
    ("Alt+Left/Right", "Shorten / lengthen notes"),
    (", / .", "Lower / raise velocity by 10"),
    ("V", "Show / hide velocity lane"),
    ("Delete / Backspace", "Remove selected notes"),
    ("Ctrl+A", "Select all notes in clip"),
    ("Ctrl+C", "Copy selected notes"),
    ("Ctrl+V", "Paste at the cursor"),
    ("Ctrl+U", "Quantize selection to grid"),
    ("Ctrl+K", "Snap notes to the song scale"),
    ("G / Shift+G", "More / less swing on selection"),
    ("[ / ]", "Finer / coarser grid"),
    ("Ctrl+= / -", "Zoom time"),
    ("Ctrl+wheel", "Zoom time at pointer"),
    ("Alt+wheel", "Zoom pitch row height"),
    ("P", "Seek to cursor"),
    ("Shift+L", "Set loop from selection"),
];
const CELL_GAP: f32 = 12.0;
const COLUMN_GAP: f32 = 24.0;

struct Section {
    title: &'static str,
    rows: Vec<HelpRow>,
    key_width: f32,
    width: f32,
}

impl Section {
    fn new(title: &'static str, rows: impl IntoIterator<Item = HelpRow>, char_width: f32) -> Self {
        // The help rows use only ASCII in the app's monospace face.
        let rows: Vec<_> = rows.into_iter().collect();
        let key_chars = rows.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
        let desc_chars = rows.iter().map(|(_, desc)| desc.len()).max().unwrap_or(0);
        let key_width = (key_chars as f32 * char_width).ceil();
        // Leave room for the scroll bar without wrapping the widest help row.
        let width = key_width + ((desc_chars + 3) as f32 * char_width).ceil() + CELL_GAP;
        Self {
            title,
            rows,
            key_width,
            width,
        }
    }

    fn show(&self, ui: &mut Ui, accent: Color32) {
        ui.label(RichText::new(self.title).strong());
        ui.add(Separator::default().spacing(2.0));
        let width = (ui.available_width() - CELL_GAP).max(0.0);
        let key_width = self.key_width.min(width * 0.45);
        let cell = |ui: &mut Ui, width, text| {
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(width);
                ui.add(Label::new(text).wrap());
            });
        };
        Grid::new(self.title)
            .min_col_width(0.0)
            .min_row_height(0.0)
            .spacing(vec2(CELL_GAP, 0.0))
            .show(ui, |ui| {
                for &(key, desc) in &self.rows {
                    cell(ui, key_width, RichText::new(key).color(accent));
                    cell(ui, width - key_width, RichText::new(desc));
                    ui.end_row();
                }
            });
    }
}

fn sections(char_width: f32) -> [Section; 8] {
    [
        Section::new(
            "General / transport",
            KEYS.iter()
                .filter(|b| !matches!(b.3, Action::ResizeDrawer(_) | Action::Reorder(_)))
                .map(|b| b.2)
                .chain([
                    SETTINGS_KEY.2,
                    ("Tab", "Focus next visible panel"),
                    ("Alt+Up/Down", "Resize roll/mixer or drag edge"),
                    KEYBOARD_MIDI_KEY.2,
                    ("White keys", "A S D F G H J K L ;"),
                    ("Black keys", "W E T Y U O P"),
                    ("Z / X", "Octave down / up"),
                    ("While on", "Piano keys override shortcuts"),
                    ("", "M does not mute"),
                    ("", "Ctrl and Alt shortcuts still work"),
                    ("", "Space, arrows and Esc still work"),
                    ("", "No notes in dialogs or text fields"),
                ]),
            char_width,
        ),
        Section::new(
            "Tracks",
            TRACK_KEYS.iter().map(|b| b.2).chain([
                ("Ctrl+Shift+Up/Down", "Move selected track one slot"),
                ("Drag header", "Move track to insertion line"),
            ]),
            char_width,
        ),
        Section::new(
            "Timeline",
            TIMELINE_KEYS
                .iter()
                .map(|row| row.2)
                .chain([HUM_KEY.2])
                .chain(TIMELINE_POINTER.iter().copied()),
            char_width,
        ),
        Section::new(
            "Automation",
            AUTOMATION_MODE_KEYS
                .iter()
                .chain(AUTOMATION_KEYS)
                .map(|row| row.2)
                .chain([
                    ("J / K", "Next / previous track"),
                    HUM_KEY.2,
                    ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo edit"),
                    ("Esc", "Leave automation mode"),
                ])
                .chain(AUTOMATION_POINTER.iter().copied()),
            char_width,
        ),
        Section::new("Piano roll", ROLL_KEYS.iter().copied(), char_width),
        Section::new(
            "Mixer",
            MIXER_KEYS
                .iter()
                .map(|row| row.2)
                .chain([("Esc", "Close mixer")]),
            char_width,
        ),
        Section::new(
            "Patch panel",
            PATCH_KEYS.iter().map(|b| b.4).chain([
                ("Alt+S", "Save to library"),
                ("Y / Esc", "Copy factory patch and edit / cancel"),
            ]),
            char_width,
        ),
        Section::new(
            "Instrument picker",
            PICKER_KEYS
                .iter()
                .filter_map(|b| b.2)
                .chain([("Down / Enter", "Return from search to results")]),
            char_width,
        ),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelpContext {
    Tracks,
    Timeline,
    Automation,
    Roll,
    Mixer,
    Patch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Help {
    context: HelpContext,
    all: bool,
    focus_button: bool,
}

impl Help {
    pub(crate) fn new(context: HelpContext) -> Self {
        Self {
            context,
            all: false,
            focus_button: true,
        }
    }

    pub(crate) fn show(&mut self, ctx: &Context, char_width: f32, accent: Color32) -> bool {
        let close = ctx
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            || super::help_pressed(ctx);
        if !close {
            self.draw(ctx, char_width, accent);
        }
        close
    }

    fn draw(&mut self, ctx: &Context, char_width: f32, accent: Color32) {
        let [
            general,
            tracks,
            timeline,
            automation,
            roll,
            mixer,
            patch,
            picker,
        ] = sections(char_width);
        let current = match self.context {
            HelpContext::Tracks => &tracks,
            HelpContext::Timeline => &timeline,
            HelpContext::Automation => &automation,
            HelpContext::Roll => &roll,
            HelpContext::Mixer => &mixer,
            HelpContext::Patch => &patch,
        };
        let left = general.width.max(tracks.width).max(picker.width);
        let right = roll
            .width
            .max(timeline.width)
            .max(automation.width)
            .max(mixer.width);
        let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::symmetric(12, 8));
        let margin = frame.total_margin().sum();
        let bounds = ctx.content_rect().shrink(12.0);
        if bounds.width() <= margin.x || bounds.height() <= margin.y {
            return;
        }
        let wide = left + COLUMN_GAP + right;
        let all = self.all;
        let side_by_side = all && wide + margin.x <= bounds.width();
        let width = (if side_by_side {
            wide
        } else if all {
            left.max(right).max(patch.width)
        } else {
            current.width.max(30.0 * char_width)
        })
        .min(bounds.width() - margin.x);
        let id = Id::unique("shortcut help");
        Modal::new(id)
            .area(
                Modal::default_area(id)
                    .default_width(width + margin.x)
                    .fade_in(false),
            )
            .frame(frame)
            .backdrop_color(Color32::TRANSPARENT)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_max_height(bounds.height() - margin.y);
                self.header(ui);
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(all)
                    .min_scrolled_height(0.0)
                    .show(ui, |ui| {
                        // Help rows are text, so they do not need the height of a button.
                        let text_height = ui.text_style_height(&TextStyle::Body);
                        let spacing = ui.spacing_mut();
                        spacing.interact_size.y = text_height;
                        spacing.item_spacing.y = 0.0;
                        if !all {
                            current.show(ui, accent);
                        } else if side_by_side {
                            let right = (ui.available_width() - left - COLUMN_GAP).max(0.0);
                            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                            ui.horizontal_top(|ui| {
                                draw_column(ui, left, [&general, &tracks, &patch, &picker], accent);
                                draw_column(
                                    ui,
                                    right,
                                    [&roll, &timeline, &automation, &mixer],
                                    accent,
                                );
                            });
                        } else {
                            draw_column(
                                ui,
                                ui.available_width(),
                                [
                                    &general,
                                    &tracks,
                                    &timeline,
                                    &automation,
                                    &roll,
                                    &mixer,
                                    &patch,
                                    &picker,
                                ],
                                accent,
                            );
                        }
                        scroll_with_keys(ui, text_height);
                    });
            });
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Keys").strong());
            let button = ui.button(if self.all { "Show fewer" } else { "Show all" });
            if std::mem::take(&mut self.focus_button) {
                button.request_focus();
                ui.ctx().request_repaint();
            }
            crate::theme::show_focus(ui, &button);
            if button.clicked() {
                self.all = !self.all;
                ui.ctx().request_repaint();
            }
            ui.label("Esc close");
        });
    }
}

fn scroll_with_keys(ui: &Ui, row_height: f32) {
    use egui::{Key, Modifiers, style::ScrollAnimation};

    let page = ui.clip_rect().height();
    let scroll = ui.input_mut(|input| {
        [
            (Key::ArrowUp, row_height),
            (Key::ArrowDown, -row_height),
            (Key::PageUp, page),
            (Key::PageDown, -page),
            (Key::Home, ui.min_rect().height()),
            (Key::End, -ui.min_rect().height()),
        ]
        .into_iter()
        .find(|(key, _)| input.consume_key(Modifiers::NONE, *key))
    });
    if let Some((_, delta)) = scroll {
        ui.scroll_with_delta_animation(vec2(0.0, delta), ScrollAnimation::none());
    }
}

fn draw_column<const N: usize>(ui: &mut Ui, width: f32, sections: [&Section; N], accent: Color32) {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        for (index, section) in sections.into_iter().enumerate() {
            if index > 0 {
                ui.add_space(4.0);
            }
            section.show(ui, accent);
        }
    });
}
