use egui::{
    Align, Align2, Color32, Context, Frame, Grid, Label, Layout, Margin, RichText, Separator,
    TextStyle, Ui, Window, vec2,
};

use super::{
    AUTOMATION_KEYS, AUTOMATION_MODE_KEYS, Action, HelpRow, KEYS, MIXER_KEYS, PATCH_KEYS,
    PICKER_KEYS, SETTINGS_KEY, TIMELINE_KEYS, TRACK_KEYS,
};

const TIMELINE_POINTER: &[HelpRow] = &[
    ("Lane click", "Point at bar and arm track"),
    ("Ruler click", "Seek to bar under pointer"),
    (
        "Wheel (vertical/horizontal)",
        "Tracks / bars; Shift pans, Ctrl zooms",
    ),
];

const AUTOMATION_POINTER: &[HelpRow] = &[
    ("Envelope click", "Add point"),
    ("Point drag", "Move point"),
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
    ("G / Shift+G", "More / less swing on selection"),
    ("[ / ]", "Finer / coarser grid"),
    ("Ctrl+= / -", "Zoom time"),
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
                .filter(|b| !matches!(b.3, Action::ResizeDrawer(_)))
                .map(|b| b.2)
                .chain([
                    SETTINGS_KEY.2,
                    ("Tab", "Focus next visible panel"),
                    ("Alt+Up/Down", "Resize drawer or drag top edge"),
                ]),
            char_width,
        ),
        Section::new("Tracks", TRACK_KEYS.iter().map(|b| b.2), char_width),
        Section::new(
            "Timeline",
            TIMELINE_KEYS
                .iter()
                .map(|row| row.2)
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
            PATCH_KEYS
                .iter()
                .map(|b| b.4)
                .chain([("Y / Esc", "Copy factory patch and edit / cancel")]),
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

pub(crate) fn show_help(ctx: &Context, char_width: f32, accent: Color32, automation_mode: bool) {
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
    let left = general.width.max(tracks.width).max(picker.width);
    let right = roll
        .width
        .max(timeline.width)
        .max(automation.width)
        .max(mixer.width);
    let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::symmetric(12, 6));
    let margin = frame.total_margin().sum().x;
    let bounds = ctx.content_rect().shrink(12.0);
    if bounds.width() <= margin || bounds.height() <= 0.0 {
        return;
    }
    let wide = left + COLUMN_GAP + right + margin;
    let side_by_side = wide <= bounds.width();
    let width = if side_by_side {
        wide
    } else {
        (left.max(right).max(patch.width) + margin).min(bounds.width())
    };

    Window::new("Keys")
        .frame(frame)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .constrain_to(bounds)
        .collapsible(false)
        .auto_sized()
        .vscroll(true)
        .default_size(vec2(width, bounds.height()))
        .min_width(width)
        .max_width(width)
        .show(ctx, |ui| {
            // Help rows are text, so they do not need the height of a button.
            let text_height = ui.text_style_height(&TextStyle::Body);
            let spacing = ui.spacing_mut();
            spacing.interact_size.y = text_height;
            spacing.item_spacing.y = 0.0;
            if side_by_side {
                let right = (ui.available_width() - left - COLUMN_GAP).max(0.0);
                ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                ui.horizontal_top(|ui| {
                    draw_column(ui, left, [&general, &tracks, &patch, &picker], accent);
                    let mut sections = [&roll, &timeline, &automation, &mixer];
                    if automation_mode {
                        sections[..3].rotate_right(1);
                    }
                    draw_column(ui, right, sections, accent);
                });
            } else {
                let width = ui.available_width();
                let mut sections = [
                    &general,
                    &tracks,
                    &timeline,
                    &automation,
                    &roll,
                    &mixer,
                    &patch,
                    &picker,
                ];
                if automation_mode {
                    sections[..4].rotate_right(1);
                }
                draw_column(ui, width, sections, accent);
            }
        });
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
