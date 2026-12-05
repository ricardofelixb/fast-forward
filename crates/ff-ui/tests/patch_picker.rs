//! The instrument picker reads and edits the live session.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, vec2};
use egui_kittest::kittest::Queryable;
use patch::{execute, frame, press, session};

#[test]
fn b_opens_the_armed_tracks_instruments_in_patch_list_order() {
    let handle = session();
    execute(&handle, "track rename", &["t1", "lead"]);
    execute(&handle, "patch new", &["z-pad"]);
    execute(&handle, "patch new", &["a-pad"]);
    execute(&handle, "track patch", &["t1", "warm-pad"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Instrument  t1 lead");
    ui.get_by_label("Enter choose  Esc close");

    let mut previous_y = 0.0;
    for label in [
        "    init      factory",
        "> * warm-pad  factory",
        "    sub-bass  factory",
        "    pluck     factory",
        "    lead      factory",
        "    keys      factory",
        "    z-pad     project",
        "    a-pad     project",
    ] {
        let y = ui.get_by_label(label).rect().center().y;
        assert!(y > previous_y, "{label} is out of order");
        previous_y = y;
    }
}

#[test]
fn choosing_with_the_keyboard_is_one_undo_step() {
    let handle = session();
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label(">   warm-pad  factory");
    press(&mut ui, Key::Enter);

    assert_eq!(handle.snapshot().tracks()[0].patch(), "warm-pad");
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    assert!(ui.query_by_label("Enter choose  Esc close").is_none());
    ui.get_by_label("Applied track patch.");
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot().tracks()[0].patch(), "init");
}

#[test]
fn live_patch_changes_keep_the_cursor_on_the_same_patch_or_row() {
    let handle = session();
    let other = handle.clone();
    execute(&other, "patch new", &["before"]);
    execute(&other, "patch new", &["picked"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    press(&mut ui, Key::End);
    ui.get_by_label(">   picked    project");

    execute(&other, "patch new", &["after"]);
    execute(&other, "track patch", &["t1", "warm-pad"]);
    ui.step();
    ui.get_by_label("    after     project");
    ui.get_by_label("  * warm-pad  factory");

    execute(&other, "patch remove", &["before"]);
    ui.step();
    ui.get_by_label(">   picked    project");
    execute(&other, "patch rename", &["picked", "renamed"]);
    ui.step();
    ui.get_by_label(">   renamed   project");
    execute(&other, "patch remove", &["renamed"]);
    ui.step();
    ui.get_by_label(">   after     project");
    execute(&other, "patch remove", &["after"]);
    ui.step();
    ui.get_by_label(">   keys      factory");
}

#[test]
fn the_cursor_and_key_hint_stay_visible_in_a_short_window() {
    let handle = session();
    for index in 0..20 {
        execute(&handle, "patch new", &[&format!("patch-{index:02}")]);
    }
    execute(&handle, "track patch", &["t1", "patch-18"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(940.0, 250.0));
    ui.step();
    press(&mut ui, Key::B);
    for (key, label) in [
        (None, "> * patch-18  project"),
        (Some(Key::Home), ">   init      factory"),
        (Some(Key::End), ">   patch-19  project"),
    ] {
        if let Some(key) = key {
            press(&mut ui, key);
        }
        ui.step();
        let heading = ui.get_by_label_contains("Instrument  t1").rect();
        let row = ui.get_by_label(label).rect();
        let hint = ui.get_by_label("Enter choose  Esc close").rect();
        assert!(
            heading.min.y >= 0.0 && hint.max.y <= 250.0,
            "{heading:?} {hint:?}"
        );
        assert!(
            row.min.y >= heading.max.y && row.max.y <= hint.min.y,
            "{row:?} not between {heading:?} and {hint:?}"
        );
    }
}
