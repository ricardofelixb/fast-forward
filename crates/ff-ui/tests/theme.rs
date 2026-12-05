//! The Omarchy palette and its egui mapping.
#![forbid(unsafe_code)]

use egui::{Color32, CornerRadius, Shadow};
use ff_ui::Palette;

#[test]
fn colors_accept_omarchy_spellings_and_fall_back_per_key() {
    let theme = Palette::parse(include_str!("fixtures/colors.toml"));
    assert_eq!(theme.accent(), Color32::from_rgb(0x7d, 0xae, 0xa3));
    let visuals = theme.visuals();
    assert_eq!(visuals.panel_fill, Color32::from_rgb(0x28, 0x28, 0x28));
    assert_eq!(visuals.text_color(), Color32::from_rgb(0xd4, 0xbe, 0x98));
    let fallback = Palette::default();
    assert_eq!(fallback.accent(), Color32::from_rgb(0xff, 0xd6, 0x0a));
    for accent in [
        "accent = #7daea3",
        "accent = \"#7daea3\"",
        "accent = \"#7daea3\" # teal",
    ] {
        let expected = format!("{accent}\nbackground = broken");
        let palette = Palette::parse(&expected);
        assert_eq!(palette.accent(), theme.accent());
        let mut mapped = palette.visuals();
        let default = fallback.visuals();
        mapped.selection.stroke = default.selection.stroke;
        mapped.text_cursor = default.text_cursor;
        assert_eq!(mapped, default);
    }
    assert_eq!(
        Palette::parse("accent = #abc").accent(),
        Color32::from_rgb(0xaa, 0xbb, 0xcc)
    );
}

#[test]
fn light_mode_and_contrast_do_not_round_the_window() {
    assert_eq!(Palette::default().on_accent(), Color32::BLACK);
    let palette = Palette::parse("mode = \"light\"\naccent = '#1e3a8a'");
    assert_eq!(palette.on_accent(), Color32::WHITE);
    for (palette, dark) in [(palette, false), (Palette::default(), true)] {
        let visuals = palette.visuals();
        assert_eq!(visuals.dark_mode, dark);
        assert_eq!(visuals.window_corner_radius, CornerRadius::ZERO);
        assert_eq!(visuals.menu_corner_radius, CornerRadius::ZERO);
        assert_eq!(visuals.window_shadow, Shadow::NONE);
        assert_eq!(visuals.popup_shadow, Shadow::NONE);
        let widgets = visuals.widgets;
        for widget in [
            widgets.inactive,
            widgets.noninteractive,
            widgets.hovered,
            widgets.active,
            widgets.open,
        ] {
            assert_eq!(widget.corner_radius, CornerRadius::ZERO);
        }
    }
}
