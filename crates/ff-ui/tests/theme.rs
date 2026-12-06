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
        assert_eq!(palette.visuals().panel_fill, fallback.visuals().panel_fill);
    }
    assert_eq!(
        Palette::parse("background = nonsense\nforeground = '#x'").visuals(),
        fallback.visuals()
    );
    assert_eq!(
        Palette::parse("accent = #abc# teal").accent(),
        Color32::from_rgb(0xaa, 0xbb, 0xcc)
    );
}

#[test]
fn track_colours_cycle_by_id_and_exclude_red() {
    for (palette, colours) in [
        (
            Palette::default(),
            [
                0x005f_afff,
                0x005f_d787,
                0x00ff_d60a,
                0x00d7_87d7,
                0x005f_d7d7,
                0x00ff_9f43,
            ],
        ),
        (
            Palette::parse(include_str!("fixtures/colors.toml")),
            [
                0x007d_aea3,
                0x00a9_b665,
                0x00d8_a657,
                0x00d3_869b,
                0x0089_b482,
                0x00e1_875c,
            ],
        ),
    ] {
        for (index, hex) in colours.into_iter().enumerate() {
            let [_, r, g, b] = u32::to_be_bytes(hex);
            let colour = palette.track_colour(&format!("t{}", index + 1));
            assert_eq!(colour, Color32::from_rgb(r, g, b));
            assert_ne!(colour, palette.visuals().error_fg_color);
        }
        for id in ["t7", "t13", "track7"] {
            assert_eq!(palette.track_colour(id), palette.track_colour("t1"));
        }
        assert_eq!(
            palette.track_colour("t18446744073709551615"),
            palette.track_colour("t3")
        );
        for id in ["t", "t0", "t1x", "t18446744073709551616"] {
            assert_eq!(palette.track_colour(id), palette.accent());
        }
    }
}

#[test]
fn missing_and_invalid_track_keys_fall_back_independently() {
    let fallback = Palette::default();
    for (id, theme) in [
        ("t4", "magenta = #123\ncyan = '#badhex'"),
        ("t5", "cyan = #123\norange = '#badhex'"),
        ("t6", "orange = #123\nmagenta = '#badhex'"),
    ] {
        let palette = Palette::parse(theme);
        for other in ["t4", "t5", "t6"] {
            let expected = if other == id {
                Color32::from_rgb(0x11, 0x22, 0x33)
            } else {
                fallback.track_colour(other)
            };
            assert_eq!(palette.track_colour(other), expected);
        }
    }
}

#[test]
fn track_fills_use_themed_contrast_and_opaque_channel_mixes() {
    let dark = Palette::parse(include_str!("fixtures/colors.toml"));
    let light = Palette::parse("mode = 'light'\nforeground = '#242424'\nbackground = '#fafafa'");
    for (palette, is_dark) in [(dark, true), (light, false)] {
        let foreground = palette.visuals().text_color();
        let background = palette.visuals().panel_fill;
        let (lighter, darker) = if is_dark {
            (foreground, background)
        } else {
            (background, foreground)
        };
        assert_eq!(palette.on(Color32::from_gray(20)), lighter);
        assert_eq!(palette.on(Color32::from_gray(240)), darker);
        // Contrast uses relative luminance, not the distance between sRGB values.
        assert_eq!(palette.on(Color32::from_gray(130)), darker);
        let colour = Color32::from_rgb(200, 120, 40);
        assert_eq!(palette.mix(colour, 1.0), colour);
        assert_eq!(palette.mix(colour, 0.0), background);
        let mixed = if is_dark {
            Color32::from_rgb(120, 80, 40)
        } else {
            Color32::from_rgb(225, 185, 145)
        };
        assert_eq!(palette.mix(colour, 0.5), mixed);
        let translucent = Color32::from_rgba_unmultiplied(200, 120, 40, 128);
        assert_eq!(palette.mix(translucent, 0.5), mixed);
    }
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
