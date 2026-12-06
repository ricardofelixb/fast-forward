//! Mixer settings shown and edited from the track list.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not use the roll helpers")]
mod roll;

use egui::{Key, Shape};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, shortcut_commands};
use roll::{execute, frame, session};

fn row_alpha(ui: &Harness<'_, Option<App>>, track: &str) -> u8 {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| {
            let Shape::Text(text) = &clipped.shape else {
                return None;
            };
            text.galley
                .job
                .text
                .trim_start()
                .starts_with(track)
                .then_some(text.override_text_color.unwrap_or(text.fallback_color).a())
        })
        .expect("painted track row")
}

#[test]
fn shows_pan_and_solo_and_dims_an_inaudible_track() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let audible = row_alpha(&ui, "t2 ");
    execute(&handle, "track pan", &["t1", "-0.3"]);
    execute(&handle, "track solo", &["t1"]);
    ui.step();
    ui.get_by_label_contains("30L S");
    assert!(row_alpha(&ui, "t2 ") < audible);
}

#[test]
fn long_track_names_leave_pan_and_solo_visible() {
    let handle = session();
    execute(
        &handle,
        "track rename",
        &["t1", "Acoustic Guitar Left Double"],
    );
    execute(&handle, "track pan", &["t1", "-0.3"]);
    execute(&handle, "track solo", &["t1"]);
    let ui = frame(&handle);
    let painted = ui.output().shapes.iter().any(|clipped| {
        let Shape::Text(text) = &clipped.shape else {
            return false;
        };
        text.galley
            .rows
            .iter()
            .any(|row| row.text().ends_with("30L S"))
            && clipped
                .clip_rect
                .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
    });
    assert!(painted, "pan and solo should fit in the painted track row");
}

#[test]
fn solos_and_pans_the_armed_track_with_one_undo_step_per_key() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track arm", &["t2"]);
    let mut ui = frame(&handle);
    let base = handle.status().undo_depth;
    ui.key_press(Key::S);
    ui.step();
    assert!(handle.snapshot().tracks()[1].soloed());
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.key_press(Key::S);
    ui.step();
    assert!(!handle.snapshot().tracks()[1].soloed());
    assert_eq!(handle.status().undo_depth, base + 2);
    ui.key_press(Key::CloseBracket);
    ui.step();
    assert_eq!(
        handle.snapshot().tracks()[1].pan().to_bits(),
        0.1_f64.to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 3);

    execute(&handle, "track pan", &["t2", "-1"]);
    ui.key_press(Key::OpenBracket);
    ui.step();
    assert_eq!(
        handle.snapshot().tracks()[1].pan().to_bits(),
        (-1.0_f64).to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 5);
    for name in ["track solo", "track pan"] {
        assert!(shortcut_commands().any(|command| command == name));
    }

    ui.key_press(Key::Tab);
    ui.step();
    for key in [Key::S, Key::CloseBracket] {
        ui.key_press(key);
        ui.step();
    }
    assert_eq!(handle.status().undo_depth, base + 5);
}
