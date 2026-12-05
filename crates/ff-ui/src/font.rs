use std::{ffi::OsString, fs, os::unix::ffi::OsStringExt, path::Path, process::Command, sync::Arc};

use egui::{FontData, FontDefinitions, FontFamily};
use skrifa::MetadataProvider as _;

/// The shell's bounded text size, or 12 when no size is set.
pub fn text_size(shell: &Path) -> f32 {
    reload_size(shell).unwrap_or(12.0)
}

pub(crate) fn reload_size(shell: &Path) -> Option<f32> {
    let text = fs::read_to_string(shell).ok()?;
    // In-place rewrites can briefly leave the file empty.
    if text.trim().is_empty() {
        return None;
    }
    let table: toml::Table = text.parse().ok()?;
    let size = table.get("font").and_then(|font| font.get("base-size"));
    let size = size.and_then(toml::Value::as_integer).unwrap_or(12);
    Some(size.clamp(8, 32) as f32)
}

pub(crate) fn matched_fonts() -> FontDefinitions {
    let path = Command::new("fc-match")
        .args(["monospace", "-f", "%{file}"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| OsString::from_vec(output.stdout));
    desktop_fonts(path.as_deref().map(Path::new))
}

/// Prefer the supplied OpenType or TrueType file, retaining egui's fallback fonts.
pub fn desktop_fonts(path: Option<&Path>) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    if let Some(data) = path.and_then(load) {
        let name = "desktop-monospace".to_owned();
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let family = fonts.families.entry(FontFamily::Monospace).or_default();
        family.insert(0, name);
    }
    fonts
}

fn load(path: &Path) -> Option<FontData> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("ttf") && !ext.eq_ignore_ascii_case("otf") {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let font = skrifa::FontRef::new(&bytes).ok()?;
    font.charmap().map(' ')?;
    Some(FontData::from_owned(bytes))
}
