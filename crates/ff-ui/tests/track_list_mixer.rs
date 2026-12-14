//! Track pan and solo display and keyboard shortcuts.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not use the roll helpers")]
mod roll;

use egui::{Key, Shape};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, shortcut_commands};
use roll::{execute, focus_roll, frame, session};

fn press(ui: &mut Harness<'_, Option<App>>, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn row_alpha(ui: &Harness<'_, Option<App>>, track: &str) -> u8 {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| {
            let Shape::Text(text) = &clipped.shape else {
                return None;
            };
            (text.galley.text() == track)
                .then_some(text.override_text_color.unwrap_or(text.fallback_color).a())
        })
        .expect("painted track row")
}

#[test]
fn shows_pan_and_solo_and_dims_an_inaudible_track() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    let audible = row_alpha(&ui, "t2");
    execute(&handle, "track pan", &["t1", "-0.3"]);
    execute(&handle, "track solo", &["t1"]);
    ui.step();
    ui.get_by_label_contains("30L S");
    assert!(row_alpha(&ui, "t2") < audible);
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
    for label in ["30L", "S"] {
        let painted = ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == label
                && clipped.clip_rect.contains_rect(text.visual_bounding_rect()))
        });
        assert!(painted, "{label} should fit in the painted track row");
    }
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
}

#[test]
fn solo_toggles_in_arrangement_roll_and_inspector() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track arm", &["t2"]);
    let mut ui = frame(&handle);

    for (pane, keys) in [
        ("Arrangement", &[][..]),
        ("Piano roll", &[(egui::Modifiers::NONE, Key::Enter)]),
        ("Device view", &[(egui::Modifiers::SHIFT, Key::Tab)]),
    ] {
        for &(mods, key) in keys {
            ui.key_press_modifiers(mods, key);
            ui.step();
        }
        press(&mut ui, Key::S);
        let snapshot = handle.snapshot();
        assert!(snapshot.tracks()[1].soloed(), "solo in {pane}");
        assert!(!snapshot.tracks()[0].soloed(), "unchanged track in {pane}");
        press(&mut ui, Key::S);
        assert!(!handle.snapshot().tracks()[1].soloed(), "unsolo in {pane}");
    }
}

#[test]
fn brackets_pan_in_arrangement_and_inspector() {
    let handle = session();
    let mut ui = frame(&handle);

    for (pane, keys) in [("Arrangement", &[][..]), ("Inspector", &[Key::I, Key::Tab])] {
        for &key in keys {
            press(&mut ui, key);
        }
        for (key, pan) in [(Key::CloseBracket, 0.1_f64), (Key::OpenBracket, 0.0)] {
            press(&mut ui, key);
            assert_eq!(
                handle.snapshot().tracks()[0].pan().to_bits(),
                pan.to_bits(),
                "{key:?} in {pane}"
            );
        }
    }
}

#[test]
fn brackets_change_the_roll_grid_without_panning() {
    let handle = session();
    execute(&handle, "track pan", &["t1", "0.3"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    for (key, beat) in [
        (Key::CloseBracket, 1.0 / 3.0),
        (Key::OpenBracket, 7.0 / 12.0),
    ] {
        press(&mut ui, key);
        assert_eq!(
            handle.snapshot().tracks()[0].pan().to_bits(),
            0.3_f64.to_bits()
        );
        press(&mut ui, Key::ArrowRight);
        press(&mut ui, Key::P);
        assert!((handle.status().transport.position - beat).abs() < f64::EPSILON);
    }
}
