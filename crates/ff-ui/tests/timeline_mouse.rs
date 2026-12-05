//! Timeline pointer gestures against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the timeline, not the roll fixture's notes"
)]
mod roll;

use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn outlines(ui: &Window, color: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output().shapes.iter().filter_map(move |clipped| {
        let Shape::Rect(rect) = &clipped.shape else {
            return None;
        };
        (rect.fill == Color32::TRANSPARENT && rect.stroke.color == color).then_some(rect.rect)
    })
}

fn bar_cursor(ui: &Window) -> Rect {
    outlines(ui, Palette::default().visuals().text_color())
        .next()
        .expect("timeline bar cursor")
}

fn lane_y(ui: &Window, track: &str) -> f32 {
    ui.get_by_label_contains(&format!("{track} "))
        .rect()
        .center()
        .y
}

fn button(ui: &mut Window, pos: Pos2, button: PointerButton, pressed: bool) {
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

fn point(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2, which: PointerButton, count: usize) {
    point(ui, pos);
    for _ in 0..count {
        button(ui, pos, which, true);
        button(ui, pos, which, false);
    }
    ui.step();
}

#[test]
fn double_click_adds_a_bar_then_focuses_the_roll_on_the_clip() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + 2.0 * bar.width(), lane_y(&ui, "t2"));
    click(&mut ui, pos, PointerButton::Primary, 2);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(clip.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.get_by_label("bar 3  c1");

    ui.run_steps(30);
    click(&mut ui, pos, PointerButton::Primary, 2);
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.key_press(Key::Enter);
    ui.step();
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 1);
}

#[test]
fn plain_click_only_arms_and_points_and_right_click_only_removes_clips() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t2", "4", "4"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let bar = bar_cursor(&ui);
    let pos = pos2(bar.center().x + bar.width(), lane_y(&ui, "t2"));
    click(&mut ui, pos, PointerButton::Primary, 1);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base);
    ui.get_by_label("bar 2  c1");

    let empty = pos + egui::vec2(bar.width(), 0.0);
    click(&mut ui, empty, PointerButton::Secondary, 1);
    assert_eq!(handle.status().undo_depth, base);
    ui.get_by_label("bar 2  c1");
    click(&mut ui, pos, PointerButton::Secondary, 1);
    assert_eq!(handle.status().undo_depth, base + 1);
    assert!(handle.snapshot().clip("c1").is_err());
}

#[test]
fn prompt_blocks_double_click_in_a_lane() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let pos = pos2(bar_cursor(&ui).center().x, lane_y(&ui, "t2"));
    ui.key_press(Key::Colon);
    ui.step();
    ui.get_by_label(":");
    click(&mut ui, pos, PointerButton::Primary, 2);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.status().undo_depth, base);
    assert!(handle.snapshot().clip("c1").is_err());
}
