//! Timeline parameter selection and editing against the CLAP fixture.
#![forbid(unsafe_code)]

#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;
#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Role, Shape, pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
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

fn readout(ui: &Window, prefix: &str) -> bool {
    ui.output().shapes.iter().any(
        |clipped| matches!(&clipped.shape, Shape::Text(text) if text.galley.text().starts_with(prefix)),
    )
}

fn button(ui: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    ui.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
    ui.step();
}

fn drag(ui: &mut Window, from: Pos2, to: Pos2, mods: Modifiers) {
    ui.event(Event::ModifiersChanged(mods));
    ui.event(Event::PointerMoved(from));
    button(ui, from, true, mods);
    ui.event(Event::PointerMoved(to));
    ui.step();
    button(ui, to, false, mods);
}

fn max_line(ui: &Window, row: Rect) -> Pos2 {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Path(path)
                if path.points.len() == 2
                    && clipped.clip_rect.y_range() == row.y_range()
                    && (path.points[0].y - row.top() - 3.0).abs() < 0.1 =>
            {
                Some(path.points[0].lerp(path.points[1], 0.5))
            }
            _ => None,
        })
        .expect("default parameter envelope at the top of the row")
}

fn painted_point(ui: &Window, row: Rect) -> Pos2 {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.rect.size() == vec2(5.0, 5.0)
                    && clipped.clip_rect.y_range() == row.y_range() =>
            {
                Some(rect.rect.center())
            }
            _ => None,
        })
        .expect("inserted breakpoint")
}

#[test]
fn search_edit_and_cycle_plugin_parameter_lanes() {
    if !plugin::in_fixture("search_edit_and_cycle_plugin_parameter_lanes") {
        return;
    }
    let handle = session();
    execute(&handle, "track plugin", &["t1", "ff.fixture"]);
    execute(&handle, "track add", &[]);
    execute(&handle, "track arm", &["t1"]);
    let mut ui = frame(&handle);
    key(&mut ui, Key::E);
    let instances = ff_clap::fixture_instances().0;
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.run();
    assert_eq!(ff_clap::fixture_instances().0, instances + 1);
    let search = By::new()
        .role(Role::TextInput)
        .label("Search automation controls");
    assert!(ui.get(search.clone()).is_focused());
    ui.get_by_label("Amp/Level");
    assert!(ui.query_by_label("Gain").is_none());
    key(&mut ui, Key::Escape);
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.run();
    assert_eq!(ff_clap::fixture_instances().0, instances + 1);
    ui.event(Event::Text("lev".into()));
    ui.step();
    ui.get_by_label("Amp/Level");
    key(&mut ui, Key::Enter);
    ui.run();
    assert!(ui.query(search.clone()).is_none());
    assert!(readout(&ui, "Amp/Level 1.000"));
    assert_eq!(handle.snapshot().track("t1").unwrap().automation(), []);

    let row = ui.get_by_label_contains("t1 ").rect();
    let base = max_line(&ui, row);
    let depth = handle.status().undo_depth;
    ui.event(Event::PointerMoved(base));
    button(&mut ui, base, true, Modifiers::NONE);
    button(&mut ui, base, false, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let project = handle.snapshot();
    assert_eq!(project.track("t2").unwrap().automation(), []);
    let lanes = project.track("t1").unwrap().automation();
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].target(), "param:1");
    assert_eq!(lanes[0].points().len(), 1);
    assert!((lanes[0].points()[0].value() - 1.0).abs() < f64::EPSILON);
    ui.run();
    let point = painted_point(&ui, row);
    drag(
        &mut ui,
        point,
        pos2(point.x, point.y + 11.0),
        Modifiers::NONE,
    );
    let expected = ((1.0 - 11.0 / f64::from(row.height() - 6.0)) * 1000.0).round() / 1000.0;
    let project = handle.snapshot();
    let value = project.track("t1").unwrap().automation()[0].points()[0].value();
    assert!((value - expected).abs() < 1e-8, "{value} != {expected}");
    assert_eq!(handle.status().undo_depth, depth + 2);

    key(&mut ui, Key::V);
    assert!(readout(&ui, "volume "));
    key(&mut ui, Key::V);
    assert!(readout(&ui, "Amp/Level "));
    execute(&handle, "track plugin", &["t1", "ff.fixture.gui"]);
    ui.step();
    assert!(readout(&ui, "Amp/Level unresolved"));
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.get_by_label("Gain");
    ui.event(Event::Text("amp".into()));
    ui.step();
    ui.get_by_label("Amp/Level");
    assert!(ui.query_by_label("Gain").is_none());
    key(&mut ui, Key::Tab);
    assert!(ui.get_by_label("Amp/Level").is_focused());
    key(&mut ui, Key::Escape);
    ui.run();
    assert!(ui.query(search).is_none());
    assert!(readout(&ui, "Amp/Level unresolved"));
}

#[test]
fn search_includes_insert_parameters_after_the_instrument_and_edits_the_insert() {
    if !plugin::in_fixture(
        "search_includes_insert_parameters_after_the_instrument_and_edits_the_insert",
    ) {
        return;
    }
    let handle = session();
    execute(&handle, "track plugin", &["t1", "ff.fixture"]);
    execute(
        &handle,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    let mut ui = frame(&handle);
    key(&mut ui, Key::E);
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.run();
    let level = ui.get_by_label("Amp/Level").rect();
    let feedback = ui.get_by_label("Fixture Effect · Feedback").rect();
    let mix = ui.get_by_label("Fixture Effect · Mix").rect();
    assert!(level.top() < feedback.top() && feedback.top() < mix.top());
    ui.event(Event::Text("feed".into()));
    ui.step();
    ui.get_by_label("Fixture Effect · Feedback");
    assert!(ui.query_by_label("Fixture Effect · Mix").is_none());
    key(&mut ui, Key::Enter);
    ui.run();
    assert!(readout(&ui, "Fixture Effect · Feedback "));
    assert_eq!(handle.snapshot().track("t1").unwrap().automation(), []);

    let row = ui.get_by_label_contains("t1 ").rect();
    let click = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Path(path)
                if path.points.len() == 2
                    && clipped.clip_rect.y_range() == row.y_range()
                    && (path.points[0].y - path.points[1].y).abs() < 0.1 =>
            {
                Some(path.points[0].lerp(path.points[1], 0.5))
            }
            _ => None,
        })
        .expect("default Feedback envelope");
    let depth = handle.status().undo_depth;
    ui.event(Event::PointerMoved(click));
    button(&mut ui, click, true, Modifiers::NONE);
    button(&mut ui, click, false, Modifiers::NONE);
    let project = handle.snapshot();
    let lanes = project.track("t1").unwrap().automation();
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].target(), "i1.param:1");
    assert_eq!(lanes[0].points().len(), 1);
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn insert_parameter_readout_keeps_precision_and_falls_back_after_clear() {
    if !plugin::in_fixture("insert_parameter_readout_keeps_precision_and_falls_back_after_clear") {
        return;
    }
    let handle = session();
    execute(
        &handle,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    execute(&handle, "automation set", &["t1", "i1.param:1", "0", "0"]);
    execute(
        &handle,
        "automation set",
        &["t1", "i1.param:1", "16", "0.9"],
    );
    // Add Level after Feedback to make sure cycling does not follow creation order.
    execute(&handle, "track plugin", &["t1", "ff.fixture"]);
    execute(&handle, "automation set", &["t1", "param:1", "0", "0.5"]);
    let mut ui = frame(&handle);
    for keypress in [Key::E, Key::ArrowRight, Key::ArrowRight] {
        key(&mut ui, keypress);
    }
    assert!(readout(&ui, "volume "));
    key(&mut ui, Key::V);
    assert!(readout(&ui, "Amp/Level "));
    key(&mut ui, Key::V);
    assert!(readout(&ui, "Fixture Effect · Feedback 0.4500 [0..0.9]"));

    execute(&handle, "automation clear", &["t1", "i1.param:1"]);
    ui.step();
    assert!(readout(&ui, "volume "));
}

#[test]
fn search_on_a_native_track_can_edit_pan() {
    let handle = session();
    let mut ui = frame(&handle);
    key(&mut ui, Key::E);
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.event(Event::Text("pan".into()));
    ui.step();
    ui.get_by_label("pan");
    key(&mut ui, Key::Enter);
    assert!(readout(&ui, "pan "));
}

#[test]
fn audio_track_search_and_removal_keep_only_the_saved_lane() {
    if !plugin::in_fixture("audio_track_search_and_removal_keep_only_the_saved_lane") {
        return;
    }
    let handle = session();
    execute(&handle, "track add", &["Audio", "--audio"]);
    execute(
        &handle,
        "track insert add",
        &["t2", "clap", "--plugin", "ff.effect"],
    );
    execute(&handle, "automation set", &["t2", "i1.param:1", "0", "0.5"]);
    let mut ui = frame(&handle);
    ui.get_by_label_contains("t2 ").click();
    ui.run();
    key(&mut ui, Key::E);
    key(&mut ui, Key::V);
    assert!(readout(&ui, "Fixture Effect · Feedback 0.5000 [0..0.9]"));
    press(&mut ui, Key::V, Modifiers::SHIFT);
    ui.run();
    ui.get_by_label("Fixture Effect · Feedback");
    ui.get_by_label("Fixture Effect · Mix");
    ui.event(Event::Text("effect mix".into()));
    ui.step();
    ui.get_by_label("Fixture Effect · Mix");
    assert!(ui.query_by_label("Fixture Effect · Feedback").is_none());
    key(&mut ui, Key::Enter);
    ui.run();
    assert!(readout(&ui, "Fixture Effect · Mix "));

    execute(&handle, "track insert remove", &["t2", "i1"]);
    ui.step();
    assert!(readout(&ui, "volume "));
    execute(&handle, "undo", &[]);
    ui.step();
    // Restoring the same insert ID must not restore its cached, empty Mix lane.
    assert!(readout(&ui, "volume "));
    key(&mut ui, Key::V);
    execute(&handle, "track insert remove", &["t2", "i1"]);
    ui.step();
    assert!(readout(&ui, "Fixture Effect · Feedback unresolved"));
}

#[test]
fn keyboard_selection_and_first_drag_use_the_selected_parameter_range() {
    if !plugin::in_fixture("keyboard_selection_and_first_drag_use_the_selected_parameter_range") {
        return;
    }
    let handle = session();
    execute(&handle, "track plugin", &["t1", "ff.fixture.gui"]);
    let mut ui = frame(&handle);
    key(&mut ui, Key::E);
    let row = ui.get_by_label_contains("t1 ").rect();
    for (name, id, navigation, expected) in [
        (
            "Amp/Level",
            "param:1",
            vec![Key::ArrowDown],
            ((1.0 - 11.0 / f64::from(row.height() - 6.0)) * 10_000.0).round() / 10_000.0,
        ),
        (
            "Gain",
            "param:0",
            vec![Key::ArrowDown, Key::ArrowUp],
            ((1.0 - 11.0 / f64::from(row.height() - 6.0)) * 128.0).round(),
        ),
    ] {
        press(&mut ui, Key::V, Modifiers::SHIFT);
        ui.run();
        for arrow in navigation {
            key(&mut ui, arrow);
        }
        key(&mut ui, Key::Enter);
        ui.run();
        assert!(readout(&ui, name));
        let start = max_line(&ui, row);
        let depth = handle.status().undo_depth;
        drag(&mut ui, start, start + vec2(0.0, 11.0), Modifiers::SHIFT);
        let project = handle.snapshot();
        let lane = project
            .track("t1")
            .unwrap()
            .automation()
            .iter()
            .find(|lane| lane.target() == id)
            .unwrap();
        assert_eq!(lane.points().len(), 1);
        let value = lane.points()[0].value();
        assert!((value - expected).abs() < 1e-8, "{value} != {expected}");
        assert_eq!(handle.status().undo_depth, depth + 1);
    }
}
