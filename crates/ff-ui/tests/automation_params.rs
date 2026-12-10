//! Timeline parameter selection and editing against the CLAP fixture.
#![forbid(unsafe_code)]

#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;
#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "only the arrangement fixture is needed here")]
mod roll;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role, Shape, pos2, vec2};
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
    key(&mut ui, Key::Tab);
    key(&mut ui, Key::E);
    press(&mut ui, Key::V, Modifiers::SHIFT);
    let search = By::new()
        .role(Role::TextInput)
        .label("Search plugin parameters");
    assert!(ui.get(search.clone()).is_focused());
    ui.get_by_label("Amp/Level");
    assert!(ui.query_by_label("Gain").is_none());
    ui.event(Event::Text("lev".into()));
    ui.step();
    ui.get_by_label("Amp/Level");
    key(&mut ui, Key::Enter);
    assert!(ui.query(search.clone()).is_none());
    assert!(readout(&ui, "Amp/Level 1.000"));
    assert!(
        handle
            .snapshot()
            .track("t1")
            .unwrap()
            .automation()
            .is_empty()
    );

    let row = ui.get_by_label_contains("t1 ").rect();
    let base = ui
        .output()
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
        .expect("default Level envelope at the top of t1");
    let depth = handle.status().undo_depth;
    ui.event(Event::PointerMoved(base));
    button(&mut ui, base, true, Modifiers::NONE);
    button(&mut ui, base, false, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let project = handle.snapshot();
    assert!(project.track("t2").unwrap().automation().is_empty());
    let lanes = project.track("t1").unwrap().automation();
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].target(), "param:1");
    assert_eq!(lanes[0].points().len(), 1);
    assert!((lanes[0].points()[0].value() - 1.0).abs() < f64::EPSILON);
    let point = ui
        .output()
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
        .expect("inserted breakpoint");
    let end = pos2(point.x, point.y + 11.0);
    ui.event(Event::PointerMoved(point));
    button(&mut ui, point, true, Modifiers::NONE);
    ui.event(Event::PointerMoved(end));
    ui.step();
    button(&mut ui, end, false, Modifiers::NONE);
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
    key(&mut ui, Key::Escape);
    assert!(ui.query(search).is_none());
    assert!(readout(&ui, "Amp/Level unresolved"));
}
