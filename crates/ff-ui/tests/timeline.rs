//! Arrangement layout and live session updates in the window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;
#[path = "fixtures/track_colour.rs"]
mod track_colours;

use std::fs;

use egui::{Color32, CornerRadius, Event, Key, Modifiers, PointerButton, Rect, Shape, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};
use track_colours::track_colour;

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

fn drag_edge(ui: &mut Harness<'_, Option<App>>, edge: egui::Pos2) {
    let destination = edge - egui::vec2(0.0, 50.0);
    for (pos, pressed) in [(edge, true), (destination, false)] {
        ui.event(Event::PointerMoved(pos));
        ui.step();
        ui.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        ui.run_steps(2);
    }
}

#[test]
fn arrangement_fills_the_window_at_startup_without_painting_the_roll() {
    let handle = session();
    execute(&handle, "note add", &["t1", "C4", "0", "1", "--vel", "127"]);
    let ui = frame(&handle);
    assert_eq!(roll::notes_painted(&ui).count(), 0);
    assert!(outlined_pane(&ui).height() > 500.0);
    assert!(ui.get_by_label_contains("t1 ").rect().height() > 40.0);
}

#[test]
fn a_taller_arrangement_fits_all_ten_tracks_without_stretching_rows() {
    let handle = session();
    for _ in 1..10 {
        execute(&handle, "track add", &[]);
    }
    let mut ui = frame(&handle);
    let height = ui.get_by_label_contains("t1 ").rect().height();
    assert!(ui.query_by_label_contains("t10 ").is_none());

    ui.set_size(egui::vec2(940.0, 730.0));
    ui.step();
    let pane = outlined_pane(&ui);
    for track in 1..=10 {
        let row = ui.get_by_label_contains(&format!("t{track} ")).rect();
        assert!(pane.expand(0.5).contains_rect(row));
        assert!((row.height() - height).abs() < 0.01);
    }
}

#[test]
fn tab_skips_the_closed_roll_and_global_keys_still_work() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let arrangement = outlined_pane(&ui);
    let header = ui.get_by_label_contains("t1 ").rect();
    assert!(arrangement.left() <= header.left() && arrangement.right() > header.right() + 100.0);
    press(&mut ui, Key::Tab);
    assert_eq!(outlined_pane(&ui), arrangement);

    press(&mut ui, Key::ArrowDown);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::M);
    assert!(handle.snapshot().tracks()[1].muted());

    press(&mut ui, Key::I);
    press(&mut ui, Key::Tab);
    let detail = outlined_pane(&ui);
    assert!(detail.top() > header.bottom());
    assert!((detail.right() - arrangement.right()).abs() < 20.0);
    press(&mut ui, Key::Tab);
    assert_eq!(outlined_pane(&ui).left(), arrangement.left());
}

#[test]
fn drawer_resize_keys_leave_room_for_both_panes() {
    let handle = session();
    let mut ui = frame(&handle);
    let body = outlined_pane(&ui);
    press(&mut ui, Key::Enter);
    let default = outlined_pane(&ui);

    let mut resize = |key| {
        for _ in 0..30 {
            ui.key_press_modifiers(Modifiers::ALT, key);
            ui.step();
        }
        outlined_pane(&ui)
    };
    let minimum = resize(Key::ArrowDown);
    assert!(minimum.height() < default.height());
    assert!(minimum.height() >= 120.0);
    assert_eq!(minimum, resize(Key::ArrowDown));
    let maximum = resize(Key::ArrowUp);
    assert!(maximum.height() > default.height());
    assert!(maximum.top() - body.top() >= 160.0);
    assert_eq!(maximum, resize(Key::ArrowUp));
}

#[test]
fn dragging_the_drawer_edge_resizes_it_without_editing_the_clip() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::Enter);
    let start = outlined_pane(&ui);
    drag_edge(&mut ui, pos2(start.center().x, start.top() - 5.0));
    let end = outlined_pane(&ui);
    assert!((start.top() - end.top() - 50.0).abs() <= 1.0);
    assert_eq!(end.bottom(), start.bottom());
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn drawer_height_survives_restart_but_visibility_does_not() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fast-forward/drawer-height");
    let handle = session();
    let make_window = || {
        let path = path.clone();
        roll::frame_with(&handle, move |app| app.with_drawer_state(path.clone()))
    };
    let mut ui = make_window();
    let closed = outlined_pane(&ui);
    press(&mut ui, Key::Enter);
    let default = outlined_pane(&ui);
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    ui.step();
    let resized = outlined_pane(&ui);
    assert!(resized.height() > default.height());
    assert!(path.is_file());
    drop(ui);

    let mut reopened = make_window();
    assert_eq!(outlined_pane(&reopened), closed);
    press(&mut reopened, Key::Enter);
    assert_eq!(outlined_pane(&reopened), resized);

    for invalid in ["garbage", "NaN", "-42"] {
        fs::write(&path, invalid).unwrap();
        let mut ui = make_window();
        press(&mut ui, Key::Enter);
        assert_eq!(outlined_pane(&ui), default);
    }
}

#[test]
fn mixer_resize_does_not_overwrite_the_saved_roll_height() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fast-forward/drawer-height");
    let handle = session();
    let make_window = || {
        let path = path.clone();
        let mut ui = roll::frame_with(&handle, move |app| app.with_drawer_state(path.clone()));
        // Leave room to grow the taller mixer without hitting the shared drawer limit.
        ui.set_size(egui::vec2(940.0, 820.0));
        ui.step();
        ui
    };
    let mut ui = make_window();
    roll::focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    ui.step();
    let roll = outlined_pane(&ui);
    press(&mut ui, Key::X);
    let mixer = ui.get_by_label("Mixer").rect();
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    ui.step();
    let nudged = ui.get_by_label("Mixer").rect();
    assert!(nudged.top() > mixer.top());
    let edge = pos2(470.0, nudged.top() - 4.0);
    drag_edge(&mut ui, edge);
    let resized = ui.get_by_label("Mixer").rect();
    assert!((nudged.top() - resized.top() - 50.0).abs() <= 1.0);
    drop(ui);

    let mut reopened = make_window();
    assert!(reopened.query_by_label("Mixer").is_none());
    roll::focus_roll(&mut reopened);
    assert_eq!(outlined_pane(&reopened), roll);
    press(&mut reopened, Key::X);
    assert_eq!(reopened.get_by_label("Mixer").rect(), resized);
}

#[test]
fn clicking_a_track_arms_it_and_keeps_the_arrangement_focused() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let tracks = outlined_pane(&ui);
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains("t2 ").click();
    ui.run_steps(2);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(outlined_pane(&ui).min, tracks.min);
}

#[test]
fn the_track_window_follows_the_selection_past_the_visible_rows() {
    let handle = session();
    for _ in 1..10 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "clip add", &["t10", "4", "4"]);
    let mut ui = frame(&handle);
    assert!(ui.query_by_label_contains("t10 ").is_none());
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
    let blocks = first_passes(&ui, &["t1", "t10"]);
    assert_eq!(blocks.len(), 1);
    assert!(row.y_range().contains(blocks[0].center().y));
}

fn first_passes(ui: &Harness<'_, Option<App>>, ids: &[&str]) -> Vec<Rect> {
    let colours: Vec<_> = ids.iter().map(|id| track_colour(id)).collect();
    let timeline_left = ui.get_by_label_contains("Master  ").rect().right();
    ui.output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if colours.contains(&rect.fill)
                    && rect.stroke.is_empty()
                    && rect.rect.left() >= timeline_left
                    && rect.rect.width() > 3.0
                    && rect.rect.top() > clipped.clip_rect.top() =>
            {
                assert_eq!(rect.corner_radius, CornerRadius::ZERO);
                assert!(clipped.clip_rect.expand(0.5).contains_rect(rect.rect));
                Some(rect.rect)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn clip_blocks_align_with_their_tracks_and_follow_external_adds_and_moves() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "clip add", &["t1", "16", "4"]);
    execute(&handle, "clip add", &["t2", "4", "4"]);
    execute(&handle, "clip add", &["t2", "4000", "4"]);
    let mut ui = frame(&handle);
    let original = first_passes(&ui, &["t1", "t2"]);
    assert_eq!(original.len(), 3);
    for (block, label) in original.iter().zip(["t1 ", "t1 ", "t2 "]) {
        let row = ui.get_by_label_contains(label).rect();
        assert!(row.y_range().contains(block.center().y));
    }
    let other = handle.clone();
    execute(&other, "clip add", &["t2", "12", "4"]);
    ui.step();
    let added = first_passes(&ui, &["t1", "t2"]);
    assert_eq!(added.len(), 4);
    assert!(original.iter().all(|block| added.contains(block)));

    execute(&other, "clip move", &["c1", "8"]);
    ui.step();
    let moved = first_passes(&ui, &["t1", "t2"]);
    assert_eq!(moved.len(), 4);
    assert!(!moved.contains(&original[0]));
    let expected = original[0].translate(egui::vec2(original[0].width(), 0.0));
    assert!((moved[0].left() - expected.left()).abs() < 0.01);
    assert_eq!(moved[1..], added[1..]);
}

#[test]
fn external_loop_edits_paint_four_contiguous_passes_with_dimmer_repeats() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "4", "8"]);
    let mut ui = frame(&handle);
    let first = first_passes(&ui, &["t1"])[0];
    execute(&handle.clone(), "clip loop", &["c1", "4"]);
    ui.step();
    let passes: Vec<_> = ui
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if (rect.rect.top() - first.top()).abs() < 0.01
                    && (rect.rect.height() - first.height()).abs() < 0.01
                    && (rect.rect.width() - first.width()).abs() < 0.01 =>
            {
                Some(rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(passes.len(), 4);
    assert_eq!(passes[0].rect, first);
    assert!((passes[3].rect.right() - first.left() - 4.0 * first.width()).abs() < 0.01);
    for pair in passes.windows(2) {
        assert!((pair[0].rect.right() - pair[1].rect.left()).abs() < 0.01);
    }
    assert!(passes[1..].iter().all(|pass| pass.fill != passes[0].fill));
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "c1 ×4")
    }));
}
