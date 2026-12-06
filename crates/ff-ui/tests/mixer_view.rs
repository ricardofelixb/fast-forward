//! The keyboard drawer switches between the mixer and the piano roll.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Key, Shape};
use egui_kittest::kittest::Queryable;
use ff_ui::Palette;
use roll::{execute, frame, session};

#[test]
fn x_toggles_the_mixer_and_enter_on_a_clip_replaces_it_with_the_roll() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "0", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    for open in [true, false] {
        ui.key_press(Key::X);
        ui.step();
        assert_eq!(ui.query_by_label("Mixer").is_some(), open);
    }
    roll::focus_roll(&mut ui);
    assert!(roll::notes_painted(&ui).count() > 0);
    ui.key_press(Key::X);
    ui.step();
    ui.get_by_label("Mixer");
    assert_eq!(roll::notes_painted(&ui).count(), 0);
    for key in [Key::Tab, Key::Tab, Key::Enter] {
        ui.key_press(key);
        ui.step();
    }
    assert!(ui.query_by_label("Mixer").is_none());
    assert!(roll::notes_painted(&ui).count() > 0);
}

#[test]
fn strips_show_mute_solo_and_sends_from_the_live_snapshot() {
    let handle = session();
    execute(&handle, "track rename", &["t1", "Lead"]);
    execute(&handle, "track add", &["Bass"]);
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
    ui.get_by_label("–");
    assert_eq!(ui.query_all_by_label("-inf").count(), 4);

    let text_style = |ui: &egui_kittest::Harness<'_, Option<ff_ui::App>>, label| {
        ui.output().shapes.iter().find_map(|clipped| {
            let Shape::Text(text) = &clipped.shape else {
                return None;
            };
            (text.galley.job.text == label && text.pos.x < bass.left()).then(|| {
                (
                    text.opacity_factor,
                    text.galley.job.sections[0].format.color,
                )
            })
        })
    };
    let accent = Palette::default().accent();
    assert!(text_style(&ui, "Lead").unwrap().0 < 1.0);
    assert_eq!(text_style(&ui, "M").unwrap().1, accent);
    assert_ne!(text_style(&ui, "S").unwrap().1, accent);
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.job.text == "LIM"
            && text.galley.job.sections[0].format.color == accent)
    }));

    execute(&handle, "track solo", &["t1"]);
    ui.step();
    assert_eq!(text_style(&ui, "S").unwrap().1, accent);
    assert!((text_style(&ui, "Lead").unwrap().0 - 1.0).abs() < f32::EPSILON);
}
