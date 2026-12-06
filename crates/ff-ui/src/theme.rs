use egui::{Color32, CornerRadius, Shadow, Stroke, Visuals, style::WidgetVisuals};

macro_rules! palette {
    ($($key:ident: $hex:literal),+ $(,)?) => {
        /// The desktop palette, with a per-color fallback.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Palette { light: bool, $(pub(crate) $key: Color32),+ }

        impl Default for Palette {
            fn default() -> Self {
                Self { light: false, $($key: color($hex).expect("fallback colors are hex")),+ }
            }
        }

        impl Palette {
            fn read(table: &toml::Table) -> Self {
                let mut palette = Self::default();
                palette.update(table);
                palette
            }

            fn update(&mut self, table: &toml::Table) {
                if let Some(mode) = table.get("mode").and_then(toml::Value::as_str) {
                    self.light = mode == "light";
                }
                $(if let Some(value) = table.get(stringify!($key)).and_then(toml::Value::as_str).and_then(color) {
                    self.$key = value;
                })+
            }
        }
    };
}

palette! {
    background: "#111111", dark_background: "#0b0b0b", darker_background: "#060606",
    lighter_background: "#1f1f1f", foreground: "#e6e6e6", dark_foreground: "#8a8a8a",
    muted: "#4a4a4a", selection: "#333333", accent: "#FFD60A", red: "#ff5f57",
    yellow: "#FFD60A", green: "#5fd787", blue: "#5fafff",
    orange: "#ff9f43", cyan: "#5fd7d7", magenta: "#d787d7",
}

impl Palette {
    /// Read Omarchy's colors, including bare hex RGB values that standard TOML treats as comments.
    pub fn parse(text: &str) -> Self {
        let text = normalized(text);
        if let Ok(table) = text.parse() {
            return Self::read(&table);
        }
        let mut palette = Self::default();
        for line in text.lines() {
            if let Ok(table) = line.parse() {
                palette.update(&table);
            }
        }
        palette
    }

    pub(crate) fn reload(text: &str) -> Option<Self> {
        let table: toml::Table = normalized(text).parse().ok()?;
        (!table.is_empty()).then(|| Self::read(&table))
    }

    /// The focus and playhead color.
    pub fn accent(&self) -> Color32 {
        self.accent
    }

    /// A stable theme color for the positive number at the end of a track ID.
    pub fn track_colour(&self, track_id: &str) -> Color32 {
        let prefix = track_id.trim_end_matches(|ch: char| ch.is_ascii_digit());
        let slot = track_id
            .strip_prefix(prefix)
            .and_then(|suffix| suffix.parse::<u64>().ok())
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| usize::try_from(n % 6).ok());
        let colours = [
            self.blue,
            self.green,
            self.yellow,
            self.magenta,
            self.cyan,
            self.orange,
        ];
        slot.map_or(self.accent, |slot| colours[slot])
    }

    /// The higher-contrast text color for an accent fill.
    pub fn on_accent(&self) -> Color32 {
        let luminance = luminance(self.accent);
        if contrast(luminance, 0.0) >= contrast(luminance, 1.0) {
            Color32::BLACK
        } else {
            Color32::WHITE
        }
    }

    /// The higher-contrast theme text color for a fill, preferring foreground on ties.
    pub fn on(&self, fill: Color32) -> Color32 {
        let fill = luminance(fill);
        if contrast(fill, luminance(self.foreground)) >= contrast(fill, luminance(self.background))
        {
            self.foreground
        } else {
            self.background
        }
    }

    /// An opaque per-channel mix of the background and the given share of a color.
    pub fn mix(&self, colour: Color32, share: f32) -> Color32 {
        let [r, g, b, _] = colour.to_srgba_unmultiplied();
        let share = if share.is_nan() {
            0.0
        } else {
            share.clamp(0.0, 1.0)
        };
        self.background
            .lerp_to_gamma(Color32::from_rgb(r, g, b), share)
    }

    /// The palette applied to sharp, flat egui widgets.
    pub fn visuals(&self) -> Visuals {
        let mut v = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        v.panel_fill = self.background;
        v.window_fill = self.background;
        v.window_stroke = Stroke::new(1.0, self.muted);
        v.extreme_bg_color = self.darker_background;
        v.faint_bg_color = self.dark_background;
        v.override_text_color = Some(self.foreground);
        v.weak_text_color = Some(self.dark_foreground);
        v.hyperlink_color = self.blue;
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.text_cursor.stroke = v.selection.stroke;
        v.text_cursor.blink = false;
        v.ime_composition.active_underline_stroke = v.selection.stroke;
        v.ime_composition.inactive_underline_stroke = v.window_stroke;
        v.code.bg_color = self.darker_background;
        v.code.corner_radius = CornerRadius::ZERO;
        v.table.corner_radius = CornerRadius::ZERO;
        v.resize_corner_size = 0.0;
        v.error_fg_color = self.red;
        v.warn_fg_color = self.yellow;
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow::NONE;
        let widget = |fill, border| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::new(1.0, border),
            corner_radius: CornerRadius::ZERO,
            fg_stroke: Stroke::new(1.0, self.foreground),
            expansion: 0.0,
        };
        v.widgets.noninteractive = widget(self.background, self.muted);
        v.widgets.inactive = widget(self.dark_background, self.muted);
        v.widgets.hovered = widget(self.lighter_background, self.muted);
        v.widgets.active = widget(self.lighter_background, self.accent);
        v.widgets.open = widget(self.selection, self.accent);
        v
    }
}

pub(crate) fn show_focus(ui: &egui::Ui, response: &egui::Response) {
    // Keep the remembered menu position visible even when the window loses focus.
    if ui.memory(|memory| memory.has_focus(response.id)) {
        ui.painter().rect_stroke(
            response.rect,
            0.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
}

fn luminance(colour: Color32) -> f32 {
    let [r, g, b, _] = colour.to_srgba_unmultiplied();
    let linear = |value: u8| {
        let s = f32::from(value) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn normalized(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if let Some((key, rest)) = line.split_once('=') {
            let rest = rest.trim_start();
            let end = rest
                .char_indices()
                .skip(1)
                .find(|&(_, ch)| ch.is_whitespace() || ch == '#')
                .map_or(rest.len(), |(i, _)| i);
            if let Some((hex, tail)) = rest.split_at_checked(end)
                && color(hex).is_some()
            {
                let _written = writeln!(out, "{key}= '{hex}'{tail}");
                continue;
            }
        }
        let _written = writeln!(out, "{line}");
    }
    out
}

fn color(hex: &str) -> Option<Color32> {
    let hex = hex.strip_prefix('#')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    let rgb = match hex.len() {
        3 => [(g & 0xf) * 17, (b >> 4) * 17, (b & 0xf) * 17],
        6 => [r, g, b],
        _ => return None,
    };
    Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
}
