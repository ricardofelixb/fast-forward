//! Keyboard editing against a device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Key, Modifiers, Shape};
use egui_kittest::Harness;
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key, mods: Modifiers) {
    ui.key_press_modifiers(mods, key);
    ui.step();
}

fn key(ui: &mut Window, key: Key) {
    press(ui, key, Modifiers::NONE);
}

fn has_text(ui: &Window, label: &str) -> bool {
    ui.output()
        .shapes
        .iter()
        .any(|clipped| matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == label))
}

#[test]
fn navigate_the_envelope_and_return_to_the_bar_cursor() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "8", "4"]);
    for (beat, value) in [("4", "-4"), ("10", "-10"), ("200", "-30")] {
        execute(&handle, "automation set", &["t1", "volume", beat, value]);
    }
    let mut ui = frame(&handle);
    key(&mut ui, Key::Tab);
    key(&mut ui, Key::ArrowRight);
    key(&mut ui, Key::E);
    assert!(has_text(&ui, "volume -4.0 dB"));
    key(&mut ui, Key::Comma);
    assert!(has_text(&ui, "volume -4.0 dB"));
    press(&mut ui, Key::ArrowRight, Modifiers::ALT);
    assert!(has_text(&ui, "volume -5.0 dB"));
    key(&mut ui, Key::Period);
    assert!(has_text(&ui, "volume -10.0 dB"));
    key(&mut ui, Key::Period);
    key(&mut ui, Key::Period);
    assert!(has_text(&ui, "volume -30.0 dB"));
    let foreground = egui::Color32::from_gray(230);
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke == egui::Stroke::new(1.0, foreground)
            && rect.rect.size() == egui::vec2(5.0, 5.0) && clipped.clip_rect.contains(rect.rect.center()))
    }));
    key(&mut ui, Key::Comma);
    assert!(has_text(&ui, "volume -10.0 dB"));
    key(&mut ui, Key::Escape);
    key(&mut ui, Key::Delete);
    assert!(handle.snapshot().clip("c1").is_err());
}
