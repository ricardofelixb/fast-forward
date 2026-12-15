//! Mixer strips and the mixer's place beside the piano roll.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Color32, Key, Rect, Shape};
use egui_kittest::kittest::Queryable;
use ff_ui::Palette;
use roll::{execute, frame, session};

#[test]
fn x_toggles_the_mixer_independently_below_the_roll() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "0", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    // Both drawers fit at their preferred heights; this tests their independence, not clamping.
    ui.set_size(egui::vec2(940.0, 760.0));
    ui.key_press(Key::X);
    ui.step();
    let mixer = ui.get_by_label("Mixer").rect();
    assert_eq!(roll::notes_painted(&ui).count(), 0);

    // From mixer focus, Tab goes to tracks, then timeline. Enter opens the roll.
    ui.key_press(Key::Tab);
    ui.step();
    roll::focus_roll(&mut ui);
    assert!(roll::notes_painted(&ui).next().unwrap().bottom() < mixer.top());
    assert_eq!(ui.get_by_label("Mixer").rect(), mixer);

    // Tab visits the mixer after the roll; Escape closes only the focused panel.
    for key in [Key::Tab, Key::Escape] {
        ui.key_press(key);
        ui.step();
    }
    assert!(ui.query_by_label("Mixer").is_none());
    assert!(roll::notes_painted(&ui).count() > 0);
    for open in [true, false] {
        ui.key_press(Key::X);
        ui.step();
        assert_eq!(ui.query_by_label("Mixer").is_some(), open);
        assert!(roll::notes_painted(&ui).count() > 0);
    }
}

#[test]
fn strips_show_mute_solo_and_sends_from_the_live_snapshot() {
    let handle = session();
    execute(&handle, "track rename", &["t1", "Lead"]);
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track volume", &["t2", "-0.01"]);
    execute(&handle, "return add", &["Verb", "--effect", "reverb"]);
    execute(&handle, "send set", &["t1", "r1", "-12"]);
    execute(&handle, "track mute", &["t1"]);
    let mut ui = frame(&handle);
    ui.key_press(Key::X);
    ui.step();

    let lead = ui.get_by_label("t1").rect();
    let bass = ui.get_by_label("t2").rect();
    let ret = ui.get_by_label("r1").rect();
    let master = ui.get_by_label("master").rect();
    assert!(lead.right() < bass.left() && bass.right() < ret.left());
    assert!(ret.right() < master.left() && master.left() > 800.0);
    ui.get_by_label("r1 -12.0");
    ui.get_by_label("r1 –");
    assert!(ui.query_by_label("-0.0 dB").is_none());
    assert_eq!(ui.query_all_by_label("-inf").count(), 4);

    let text_style = |ui: &egui_kittest::Harness<'_, Option<ff_ui::App>>, label, bounds: Rect| {
        ui.output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(text)
                    if text.galley.text() == label
                        && bounds.contains(text.visual_bounding_rect().center()) =>
                {
                    Some((
                        text.fallback_color.a(),
                        text.galley.job.sections[0].format.color,
                    ))
                }
                _ => None,
            })
            .unwrap()
    };
    let lead_opacity = |ui: &egui_kittest::Harness<'_, Option<ff_ui::App>>| {
        text_style(ui, "Lead", ui.get_by_label("Lead").rect()).0
    };
    let palette = Palette::default();
    let assert_flag =
        |ui: &egui_kittest::Harness<'_, Option<ff_ui::App>>, label, fill: Option<Color32>| {
            let cell = ui
                .query_all_by_label(label)
                .find(|node| node.rect().right() < bass.left())
                .unwrap()
                .rect();
            let paint = ui
                .output()
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Rect(rect) if cell.contains_rect(rect.rect) => Some(rect),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                paint.fill,
                fill.unwrap_or(Color32::TRANSPARENT),
                "{label} fill"
            );
            if fill.is_none() {
                assert!(
                    (paint.stroke.width - 1.0).abs() < f32::EPSILON,
                    "{label} frame"
                );
            }
            let color = fill.map_or(Color32::from_rgb(138, 138, 138), |fill| palette.on(fill));
            assert_eq!(
                text_style(ui, label, cell),
                (u8::MAX, color),
                "{label} text style"
            );
        };
    assert!(lead_opacity(&ui) < u8::MAX);
    assert_flag(&ui, "M", Some(Color32::from_rgb(255, 214, 10)));
    assert_flag(&ui, "S", None);
    let limiter = ui.get_by_label("LIM").rect();
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if limiter.contains_rect(rect.rect)
            && rect.fill == palette.accent())
    }));

    execute(&handle, "track solo", &["t1"]);
    ui.step();
    assert_flag(&ui, "S", Some(Color32::from_rgb(95, 215, 135)));
    assert_eq!(lead_opacity(&ui), u8::MAX);
}
