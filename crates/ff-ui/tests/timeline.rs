//! Arrangement layout and live session updates in the window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the window fixture, not the piano roll's notes"
)]
mod roll;

use egui::{Color32, Key, Rect, Shape};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

fn outlined_pane(ui: &Harness<'_, Option<App>>) -> Rect {
    ui.output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT
                    && rect.stroke.color == Palette::default().accent() =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("the focused pane has an accent outline")
}

fn press(ui: &mut Harness<'_, Option<App>>, key: Key) {
    ui.key_press(key);
    ui.step();
}

#[test]
fn tab_visits_the_arrangement_then_the_roll_and_global_keys_still_work() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let tracks = outlined_pane(&ui);
    press(&mut ui, Key::Tab);
    let timeline = outlined_pane(&ui);
    assert!((timeline.left() - tracks.right()).abs() < 1.0);
    assert!((timeline.top() - tracks.top()).abs() < 1.0);
    assert!((timeline.bottom() - tracks.bottom()).abs() < 1.0);

    press(&mut ui, Key::ArrowDown);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::M);
    assert!(handle.snapshot().tracks()[1].muted());

    press(&mut ui, Key::Tab);
    let roll = outlined_pane(&ui);
    assert!(roll.top() >= timeline.bottom());
    assert!(roll.left() < timeline.left());
    press(&mut ui, Key::Tab);
    assert_eq!(outlined_pane(&ui), tracks);
}

#[test]
fn clicking_a_track_arms_it_and_focuses_the_track_list() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let tracks = outlined_pane(&ui);
    press(&mut ui, Key::Tab);
    ui.get_by_label_contains("t2 ").click();
    ui.run_steps(2);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(outlined_pane(&ui), tracks);
}

#[test]
fn the_track_window_follows_the_selection_beyond_eight_rows() {
    let handle = session();
    for _ in 1..10 {
        execute(&handle, "track add", &[]);
    }
    let mut ui = frame(&handle);
    assert_eq!(ui.query_all_by_label_contains("t9 ").count(), 0);
    for _ in 1..10 {
        press(&mut ui, Key::ArrowDown);
    }
    assert_eq!(handle.status().armed.as_deref(), Some("t10"));
    let row = ui.get_by_label_contains("t10 ").rect();
    let tracks = outlined_pane(&ui);
    assert!(
        tracks.expand(0.5).contains_rect(row),
        "row {row:?} outside {tracks:?}"
    );
    assert_eq!(ui.query_all_by_label_contains("t1 ").count(), 0);
}
