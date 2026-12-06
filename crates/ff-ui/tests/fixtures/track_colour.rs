use egui::Color32;
use ff_ui::Palette;

pub(super) fn track_colour(id: &str) -> Color32 {
    Palette::default().track_colour(id)
}
