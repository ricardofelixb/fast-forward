//! Keyboard editing against a device-free arrangement session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Color32, Event, Key, Modifiers, Pos2, Role, Shape, epaint::PathStroke};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Command, Point, Ticks};
use ff_engine::SessionHandle;
use ff_ui::{App, UiOptions};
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
    let foreground = Color32::from_gray(230);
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

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

fn enter_mode(ui: &mut Window) {
    key(ui, Key::E);
}

#[test]
fn fade_edits_are_individually_undoable_and_redoable() {
    let handle = session();
    execute(&handle, "track volume", &["t1", "-6"]);
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    key(&mut ui, Key::Enter);
    near(points(&handle, "t1", "volume")[0].value(), -6.0);
    assert!(has_text(&ui, "volume -6.0 dB"));
    key(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, depth + 1);
    for _ in 0..8 {
        key(&mut ui, Key::ArrowRight);
    }
    key(&mut ui, Key::Enter);
    assert!(has_text(&ui, "bar 9"));
    for expected in [-7.0, -8.0, -9.0] {
        key(&mut ui, Key::ArrowDown);
        let points = points(&handle, "t1", "volume");
        assert_eq!(points[1].beat(), Ticks::try_from(32.0).unwrap());
        near(points[1].value(), expected);
        assert!(has_text(&ui, &format!("volume {expected:.1} dB")));
    }
    assert_eq!(handle.status().undo_depth, depth + 5);
    for value in [-8.0, -7.0, -6.0] {
        press(&mut ui, Key::Z, Modifiers::CTRL);
        near(points(&handle, "t1", "volume")[1].value(), value);
    }
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(points(&handle, "t1", "volume").len(), 1);
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(points(&handle, "t1", "volume"), []);
    assert_eq!(handle.status().undo_depth, depth);
    press(&mut ui, Key::Z, Modifiers::CTRL | Modifiers::SHIFT);
    near(points(&handle, "t1", "volume")[0].value(), -6.0);
}

#[test]
fn steps_use_the_envelope_and_target_scale_without_exceeding_limits() {
    let handle = session();
    for (beat, value) in [("0", "-60"), ("8", "6")] {
        execute(&handle, "automation set", &["t1", "volume", beat, value]);
    }
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "automation set",
        &["t1", "filter1.cutoff", "8", "200"],
    );
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    key(&mut ui, Key::ArrowDown);
    assert_eq!(handle.status().undo_depth, depth);
    assert!(has_text(&ui, "The breakpoint is at the value limit."));
    key(&mut ui, Key::ArrowRight);
    key(&mut ui, Key::ArrowDown);
    near(points(&handle, "t1", "volume")[1].value(), -28.0);
    assert_eq!(handle.status().undo_depth, depth + 1);
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(points(&handle, "t1", "volume").len(), 2);
    key(&mut ui, Key::ArrowRight);
    key(&mut ui, Key::ArrowUp);
    assert_eq!(handle.status().undo_depth, depth);
    press(&mut ui, Key::ArrowDown, Modifiers::SHIFT);
    near(points(&handle, "t1", "volume")[1].value(), 5.9);

    key(&mut ui, Key::V);
    key(&mut ui, Key::ArrowUp);
    let semitone = 200.0 * 2.0_f64.powf(1.0 / 12.0);
    near(points(&handle, "t1", "filter1.cutoff")[0].value(), semitone);
    press(&mut ui, Key::ArrowUp, Modifiers::SHIFT);
    near(
        points(&handle, "t1", "filter1.cutoff")[0].value(),
        semitone * 2.0_f64.powf(1.0 / 120.0),
    );
}

#[test]
fn hold_picker_and_arrow_keys_write_a_binary_lane() {
    let handle = session();
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.event(Event::Text("hold".into()));
    ui.step();
    key(&mut ui, Key::Enter);
    press(&mut ui, Key::ArrowUp, Modifiers::SHIFT);
    key(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::ArrowDown, Modifiers::SHIFT);
    let points = points(&handle, "t1", "hold");
    assert_eq!(points.len(), 2);
    assert_eq!(points[0].beat(), Ticks::ZERO);
    near(points[0].value(), 1.0);
    assert_eq!(points[1].beat(), Ticks::BAR);
    near(points[1].value(), 0.0);
}

#[test]
fn time_moves_follow_the_point_but_do_not_cross_neighbors() {
    let handle = session();
    for (beat, value) in [("0", "-3"), ("7", "-12")] {
        execute(&handle, "automation set", &["t1", "volume", beat, value]);
    }
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    let moved_beat = || points(&handle, "t1", "volume")[0].beat();
    press(&mut ui, Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, depth);
    press(&mut ui, Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(moved_beat(), Ticks::BAR);
    assert!(has_text(&ui, "volume -3.0 dB"));
    press(&mut ui, Key::ArrowRight, Modifiers::SHIFT);
    let stop = Ticks::try_from(7.0)
        .unwrap()
        .checked_sub(Ticks::ONE)
        .unwrap();
    assert_eq!(moved_beat(), stop);
    press(&mut ui, Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, depth + 2);
    press(&mut ui, Key::ArrowLeft, Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(
        moved_beat(),
        stop.checked_sub(Ticks::try_from(1.0).unwrap()).unwrap()
    );
    assert_eq!(handle.status().undo_depth, depth + 3);
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(moved_beat(), stop);
}

#[test]
fn the_exact_value_prompt_owns_input_until_submission() {
    let handle = session();
    let live = handle.clone();
    let depth = handle.status().undo_depth;
    let mut ui = Harness::builder()
        .with_size(egui::vec2(940.0, 600.0))
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    App::new(
                        ui.ctx(),
                        live.clone(),
                        UiOptions {
                            controller: None,
                            parse_line: |line| {
                                let words: Vec<_> = line.split_whitespace().collect();
                                let args = words
                                    .strip_prefix(&["automation", "set"])
                                    .ok_or_else(|| anyhow::anyhow!("unexpected test command"))?;
                                Ok(Command::parse_text("automation set", args)?.into())
                            },
                        },
                    )
                })
                .show(ui);
            },
            None,
        );
    enter_mode(&mut ui);
    for _ in 0..8 {
        key(&mut ui, Key::ArrowRight);
    }
    key(&mut ui, Key::G);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("automation set t1 volume 32 "),
    );
    key(&mut ui, Key::ArrowUp);
    key(&mut ui, Key::U);
    press(&mut ui, Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, depth);
    key(&mut ui, Key::End);
    ui.event(Event::Text("-48".into()));
    ui.step();
    key(&mut ui, Key::Enter);
    let points = points(&handle, "t1", "volume");
    assert_eq!(points[0].beat(), Ticks::try_from(32.0).unwrap());
    near(points[0].value(), -48.0);
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn toggle_remove_and_clear_act_on_the_armed_tracks_shown_target() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "track patch", &["t2", "pad"]);
    for beat in ["0", "4", "8"] {
        execute(
            &handle,
            "automation set",
            &["t2", "filter1.cutoff", beat, "400"],
        );
    }
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    key(&mut ui, Key::J);
    key(&mut ui, Key::V);
    key(&mut ui, Key::ArrowUp);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    near(
        points(&handle, "t2", "filter1.cutoff")[0].value(),
        400.0 * 2.0_f64.powf(1.0 / 12.0),
    );
    assert_eq!(points(&handle, "t1", "volume"), []);

    let enabled = || handle.snapshot().track("t2").unwrap().automation()[0].enabled();
    let red = Color32::from_rgb(255, 95, 87);
    let muted = Color32::from_rgb(74, 74, 74);
    let lines = |ui: &Window, color| -> Vec<Vec<Pos2>> {
        ui.output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Path(path) if path.stroke == PathStroke::new(2.0, color) => {
                    Some(path.points.clone())
                }
                _ => None,
            })
            .collect()
    };
    let active = lines(&ui, red);
    assert_eq!(active.len(), 1);
    key(&mut ui, Key::U);
    assert!(!enabled());
    assert_eq!(lines(&ui, red), Vec::<Vec<Pos2>>::new());
    assert!(lines(&ui, muted).contains(&active[0]));
    assert!(has_text(&ui, "filter1.cutoff 424 Hz off"));
    key(&mut ui, Key::U);
    assert!(enabled());
    press(&mut ui, Key::Backspace, Modifiers::CTRL);
    assert_eq!(points(&handle, "t2", "filter1.cutoff"), []);
    assert_eq!(handle.status().undo_depth, depth + 4);
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(points(&handle, "t2", "filter1.cutoff").len(), 3);

    for (key_to_press, remaining) in [(Key::Delete, 2), (Key::Backspace, 1), (Key::Delete, 0)] {
        key(&mut ui, key_to_press);
        assert_eq!(points(&handle, "t2", "filter1.cutoff").len(), remaining);
        key(&mut ui, Key::Period);
    }
    assert_eq!(handle.snapshot().track("t2").unwrap().automation(), []);
    let depth = handle.status().undo_depth;
    key(&mut ui, Key::U);
    press(&mut ui, Key::Backspace, Modifiers::CTRL);
    key(&mut ui, Key::Delete);
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn unresolved_target_refuses_edits_and_help_lists_the_mode() {
    let handle = session();
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "automation set",
        &["t1", "filter1.cutoff", "0", "200"],
    );
    let mut ui = frame(&handle);
    enter_mode(&mut ui);
    key(&mut ui, Key::V);
    execute(&handle, "patch new", &["mypad", "--from", "pad"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    execute(&handle, "block remove", &["mypad", "filter1"]);
    let depth = handle.status().undo_depth;
    for edit in [Key::Enter, Key::ArrowUp, Key::Delete, Key::U, Key::G] {
        key(&mut ui, edit);
        assert!(has_text(&ui, "filter1.cutoff unresolved"));
        assert!(has_text(&ui, "filter1.cutoff is unresolved."));
        assert_eq!(handle.status().undo_depth, depth);
    }
    key(&mut ui, Key::Questionmark);
    assert!(ui.query_by_label("Automation").is_some());
    assert!(
        ui.query_by_label("Type an exact breakpoint value")
            .is_some()
    );
}
