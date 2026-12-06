//! Breakpoint gestures against a real, device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Point;
use ff_engine::SessionHandle;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn key(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn enter_mode(ui: &mut Window) -> Rect {
    key(ui, Key::Tab);
    let color = Palette::default().visuals().text_color();
    let bar = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT && rect.stroke.color == color =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("timeline bar cursor");
    key(ui, Key::E);
    bar
}

fn row(ui: &Window, track: &str) -> Rect {
    ui.get_by_label_contains(&format!("{track} ")).rect()
}

fn volume_y(row: Rect, db: f32) -> f32 {
    row.bottom() - 3.0 - (row.height() - 6.0) * (db + 60.0) / 66.0
}

fn button(ui: &mut Window, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    });
    ui.step();
}

fn point(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2, which: PointerButton, count: usize, mods: Modifiers) {
    ui.event(Event::ModifiersChanged(mods));
    point(ui, pos);
    for _ in 0..count {
        button(ui, pos, which, true, mods);
        button(ui, pos, which, false, mods);
    }
    ui.step();
}

fn points(handle: &SessionHandle, track: &str, target: &str) -> Vec<Point> {
    handle
        .snapshot()
        .track(track)
        .expect("fixture track")
        .automation()
        .iter()
        .find(|lane| lane.target() == target)
        .map_or_else(Vec::new, |lane| lane.points().to_vec())
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn click_on_fade_inserts_without_changing_its_value() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "automation set", &["t2", "volume", "0", "0"]);
    execute(&handle, "automation set", &["t2", "volume", "32", "-60"]);
    let mut ui = frame(&handle);
    let bar = enter_mode(&mut ui);
    let lane = row(&ui, "t2");
    let x = bar.left() + 4.0 * bar.width();
    click(
        &mut ui,
        pos2(x, volume_y(lane, -30.0)),
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    let fade = points(&handle, "t2", "volume");
    assert_eq!(fade.len(), 3);
    near(fade[1].beat().beats(), 16.0, 0.0);
    near(fade[1].value(), -30.0, 0.05);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 5");

    ui.run_steps(30);
    click(
        &mut ui,
        pos2(x + bar.width(), volume_y(lane, -37.5) - 10.0),
        PointerButton::Primary,
        1,
        Modifiers::NONE,
    );
    assert_eq!(points(&handle, "t2", "volume"), fade);
    ui.get_by_label("bar 6");
}
