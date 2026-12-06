//! Velocity lane gestures preview locally and commit on release.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect,
    Shape, TouchPhase, epaint::RectShape, pos2, vec2,
};
use egui_kittest::Harness;
use ff_engine::SessionHandle;
use ff_ui::{App, Palette};
use roll::{execute, focus_roll, frame, notes_painted, session};

type RollFrame = Harness<'static, Option<App>>;

fn grid_and_note(ui: &RollFrame) -> (Rect, Rect) {
    let loud = notes_painted(ui).next().expect("the loud note is drawn");
    let colour = Palette::default().track_colour("t1");
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(note) if note.fill == colour && note.rect == loud => {
                Some((clipped.clip_rect, note.rect))
            }
            _ => None,
        })
        .expect("the loud note is drawn in the grid")
}

fn roll_bounds(ui: &RollFrame) -> Rect {
    let (grid, _) = grid_and_note(ui);
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(outline)
                if outline.fill == Color32::TRANSPARENT
                    && outline.stroke.color == Palette::default().accent()
                    && outline.rect.left() < grid.left()
                    && outline.rect.top() < grid.top()
                    && outline.rect.contains_rect(grid) =>
            {
                Some(outline.rect)
            }
            _ => None,
        })
        .expect("the focus outline surrounds the roll")
}

fn stems(ui: &RollFrame) -> impl Iterator<Item = &RectShape> {
    ui.output().shapes.iter().filter_map(|clipped| {
        let Shape::Rect(stem) = &clipped.shape else {
            return None;
        };
        ((stem.rect.width() - 3.0).abs() < 0.01
            && (stem.rect.bottom() - clipped.clip_rect.bottom()).abs() < 0.01
            && stem.fill != Color32::TRANSPARENT)
            .then_some(stem)
    })
}

fn has_label(ui: &RollFrame, label: &str) -> bool {
    ui.output()
        .shapes
        .iter()
        .any(|clipped| matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == label))
}

fn scroll(ui: &mut RollFrame, delta: f32, modifiers: Modifiers) {
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, delta),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers,
    });
    ui.step();
}

fn press_with(ui: &mut RollFrame, at: Pos2, modifiers: Modifiers) {
    point(ui, at);
    ui.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    ui.step();
}

fn press(ui: &mut RollFrame, at: Pos2) {
    press_with(ui, at, Modifiers::NONE);
}

fn point(ui: &mut RollFrame, at: Pos2) {
    ui.event(Event::PointerMoved(at));
    ui.step();
}

fn release(ui: &mut RollFrame, at: Pos2) {
    ui.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

fn click(ui: &mut RollFrame, at: Pos2) {
    press(ui, at);
    release(ui, at);
}

fn velocities(handle: &SessionHandle) -> Vec<u8> {
    handle.snapshot().tracks()[0]
        .notes()
        .into_iter()
        .map(ff_core::Note::vel)
        .collect()
}

#[test]
fn lane_reserves_four_rows_only_when_the_drawer_has_room() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let (grid, note) = grid_and_note(&ui);
    assert!((roll_bounds(&ui).bottom() - grid.bottom() - 4.0 * note.height() - 1.0).abs() < 0.01);
    assert!(grid.height() >= 4.0 * note.height());

    ui.set_size(vec2(940.0, 300.0));
    ui.run();
    let (short_grid, _) = grid_and_note(&ui);
    assert!(short_grid.height() < 8.0 * note.height() + 1.0);
    assert!((roll_bounds(&ui).bottom() - short_grid.bottom()).abs() < 0.01);
    assert!(!has_label(&ui, "vel"));
    assert_eq!(stems(&ui).count(), 0);
}

#[test]
fn empty_lane_clicks_and_drags_do_not_edit_notes_or_change_the_selection() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let (grid, note) = grid_and_note(&ui);
    let at = pos2(note.left() - 5.0, roll_bounds(&ui).bottom() - 5.0);
    let baseline = handle.status();

    click(&mut ui, at);
    click(&mut ui, at);
    press(&mut ui, at);
    let to = note.right_top() + vec2(5.0, -3.0);
    ui.hover_at(to);
    ui.step();
    ui.drop_at(to);
    ui.step();
    assert_eq!(handle.status().revision, baseline.revision);
    assert_eq!(grid_and_note(&ui).1, note);

    let selected = |ui: &RollFrame| {
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(shape) if shape.rect == note
                && shape.stroke.color == Color32::from_gray(0xe6))
        })
    };
    assert!(!selected(&ui), "a drag from the lane cannot box-select");
    click(&mut ui, note.center());
    assert!(selected(&ui));
    click(&mut ui, at);
    assert!(selected(&ui), "a lane click leaves the selection in place");
    assert!(at.y > grid.bottom());
    // egui can give clicks just outside a widget to the closest interactive widget.
    let near_divider = pos2(at.x, roll_bounds(&ui).bottom() - 4.0 * note.height() + 1.0);
    click(&mut ui, near_divider);
    assert!(selected(&ui), "a click near the divider stays in the lane");
}

#[test]
fn stem_press_replaces_or_extends_selection_before_release() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    for beat in ["1", "2", "3"] {
        execute(
            &handle,
            "note add",
            &["t1", "C4", beat, "0.5", "--vel", "127"],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let positions: Vec<_> = stems(&ui).map(|stem| stem.rect.left_center()).collect();
    let selected = |ui: &RollFrame| {
        stems(ui)
            .filter(|stem| !stem.stroke.is_empty())
            .map(|stem| stem.rect.left_center())
            .collect::<Vec<_>>()
    };
    let base = handle.status();
    for (at, modifiers, expected) in [
        (positions[0], Modifiers::NONE, &positions[..1]),
        (positions[1], Modifiers::SHIFT, &positions[..2]),
        (positions[0], Modifiers::NONE, &positions[..2]),
        (positions[2], Modifiers::NONE, &positions[2..]),
        (
            positions[2] + vec2(5.0, 0.0),
            Modifiers::NONE,
            &positions[2..],
        ),
    ] {
        press_with(&mut ui, at, modifiers);
        assert_eq!(selected(&ui), expected);
        ui.drop_at(at);
        ui.step();
        assert_eq!(selected(&ui), expected);
    }
    assert_eq!(handle.status().revision, base.revision);
    assert_eq!(handle.status().undo_depth, base.undo_depth);
}

#[test]
fn dragging_an_unselected_stem_edits_only_its_note_and_undo_restores_it() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "64"],
    );
    execute(
        &handle,
        "note add",
        &["t1", "C4", "2", "0.5", "--vel", "100"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let positions: Vec<_> = stems(&ui).map(|stem| stem.rect.left_center()).collect();
    click(&mut ui, positions[1]);
    let base = handle.status();

    let from = positions[0];
    let to = from - vec2(0.0, 20.0);
    press(&mut ui, from);
    point(&mut ui, to);
    assert_eq!(velocities(&handle), [64, 100]);
    assert_eq!(handle.status().revision, base.revision);
    release(&mut ui, to);
    assert_eq!(velocities(&handle), [84, 100]);
    assert_eq!(handle.status().undo_depth, base.undo_depth + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(velocities(&handle), [64, 100]);
    assert_eq!(handle.status().undo_depth, base.undo_depth);

    // A one-pixel motion still edits, below egui's normal drag threshold.
    press(&mut ui, from);
    release(&mut ui, from - vec2(0.0, 1.0));
    assert_eq!(velocities(&handle), [65, 100]);
}

#[test]
fn selected_velocities_stay_relative_until_release_and_share_one_undo() {
    let handle = session();
    for (beat, vel) in [("1", "30"), ("2", "64"), ("3", "120")] {
        execute(
            &handle,
            "note add",
            &["t1", "C4", beat, "0.5", "--vel", vel],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.step();
    let from = stems(&ui).nth(1).unwrap().rect.left_center();
    let to = from - vec2(0.0, 20.0);
    let base = handle.status();

    press(&mut ui, from);
    point(&mut ui, from - vec2(0.0, 200.0));
    point(&mut ui, to);
    release(&mut ui, to);
    assert_eq!(velocities(&handle), [50, 84, 127]);
    assert_eq!(handle.status().undo_depth, base.undo_depth + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(velocities(&handle), [30, 64, 120]);
    assert_eq!(handle.status().undo_depth, base.undo_depth);

    let down = from + vec2(0.0, 200.0);
    press(&mut ui, from);
    point(&mut ui, down);
    release(&mut ui, down);
    assert_eq!(velocities(&handle), [1, 1, 1]);
    assert_eq!(handle.status().undo_depth, base.undo_depth + 1);

    ui.step();
    let pinned = stems(&ui).nth(1).unwrap().rect.left_center();
    let before = handle.status();
    press(&mut ui, pinned);
    point(&mut ui, down);
    release(&mut ui, down);
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
}

#[test]
fn escape_and_return_to_origin_leave_no_edit_and_roll_keys_wait() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1.125", "0.5", "--vel", "64"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let from = stems(&ui).next().unwrap().rect.left_center();
    let to = from - vec2(0.0, 20.0);
    let base = handle.status();

    press(&mut ui, from);
    point(&mut ui, to);
    ui.key_press(Key::Period);
    ui.key_press_modifiers(Modifiers::CTRL, Key::U);
    ui.key_press(Key::V);
    ui.step();
    assert_eq!(
        stems(&ui).count(),
        1,
        "V cannot hide the lane during a drag"
    );
    assert_eq!(handle.status().revision, base.revision);
    ui.key_press(Key::Escape);
    ui.step();
    release(&mut ui, to);
    assert_eq!(velocities(&handle), [64]);

    press(&mut ui, from);
    point(&mut ui, to);
    point(&mut ui, from);
    release(&mut ui, from);
    assert_eq!(handle.status().revision, base.revision);
    assert_eq!(handle.status().undo_depth, base.undo_depth);
}

#[test]
fn drag_previews_stem_note_and_gutter_until_escape() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "64"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let stem = stems(&ui).next().unwrap();
    let height = stem.rect.height();
    let from = stem.rect.left_center();
    let base = handle.status();
    assert_eq!(notes_painted(&ui).count(), 0);

    press(&mut ui, from);
    let to = from - vec2(0.0, 63.0);
    point(&mut ui, to);
    assert_eq!(velocities(&handle), [64]);
    assert_eq!(handle.status().revision, base.revision);
    let stem = stems(&ui).next().unwrap();
    assert!((stem.rect.height() - height * 127.0 / 64.0).abs() < 0.01);
    let loud_note = notes_painted(&ui).next().unwrap();
    assert!((loud_note.left() - from.x).abs() < 0.01);
    assert!(has_label(&ui, "vel 127"));

    ui.key_press(Key::Escape);
    ui.step();
    assert!((stems(&ui).next().unwrap().rect.height() - height).abs() < 0.01);
    assert_eq!(notes_painted(&ui).count(), 0);
    assert!(!has_label(&ui, "vel 127"));
    release(&mut ui, to);
    assert_eq!(handle.status().revision, base.revision);
}

#[test]
fn drag_keeps_press_velocities_and_commits_only_surviving_notes() {
    let handle = session();
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1", "0.5", "--vel", "30"],
    );
    execute(
        &handle,
        "note add",
        &["t1", "C4", "2", "0.5", "--vel", "64"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.step();
    let from = stems(&ui).next().unwrap().rect.left_center();
    let to = from - vec2(0.0, 20.0);
    press(&mut ui, from);
    point(&mut ui, to);
    execute(&handle, "note remove", &["n1"]);
    execute(&handle, "note set", &["n2", "--vel", "90"]);
    let before_release = handle.status();
    release(&mut ui, to);
    assert_eq!(velocities(&handle), [84]);
    assert_eq!(handle.status().undo_depth, before_release.undo_depth + 1);
}

#[test]
fn stems_follow_note_starts_in_time_but_not_in_pitch() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    for (beat, vel) in [("1", "1"), ("2", "64"), ("3", "127")] {
        execute(
            &handle,
            "note add",
            &["t1", "C4", beat, "0.5", "--vel", vel],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let (grid, loud) = grid_and_note(&ui);
    let lane_height = 4.0 * loud.height();
    let palette = Palette::default();
    let colour = palette.track_colour("t1");
    let fills = [0.4, 0.7, 1.0].map(|share| palette.mix(colour, share));
    let geometry = |ui: &RollFrame| {
        let stems: Vec<_> = stems(ui).collect();
        assert_eq!(stems.len(), 3);
        for (stem, fill) in stems.iter().zip(fills) {
            let note = ui
                .output()
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Rect(note)
                        if clipped.clip_rect.top() < grid.bottom() && note.fill == fill =>
                    {
                        Some(note.rect)
                    }
                    _ => None,
                })
                .expect("each stem has a note of the same fill");
            assert_eq!(stem.fill, fill);
            assert!((stem.rect.left() - note.left()).abs() < 0.01);
        }
        stems.iter().map(|stem| stem.rect).collect::<Vec<_>>()
    };
    let original = geometry(&ui);
    for (stem, expected) in original
        .iter()
        .zip([2.0, lane_height * 64.0 / 127.0, lane_height])
    {
        assert!((stem.height() - expected).abs() < 0.01);
        assert!((stem.bottom() - roll_bounds(&ui).bottom()).abs() < 0.01);
    }
    ui.hover_at(pos2(grid.left() + 5.0, original[0].center().y));
    ui.step();
    scroll(&mut ui, -1.0, Modifiers::SHIFT);
    let panned = geometry(&ui);
    assert!(panned[0].left() < original[0].left());
    scroll(&mut ui, 1.0, Modifiers::CTRL);
    let zoomed = geometry(&ui);
    assert!(zoomed[2].left() - zoomed[0].left() > panned[2].left() - panned[0].left());
    let note = grid_and_note(&ui).1;
    scroll(&mut ui, 1.0, Modifiers::NONE);
    assert!(grid_and_note(&ui).1.top() > note.top());
    assert_eq!(geometry(&ui), zoomed);
    scroll(&mut ui, 12.0, Modifiers::NONE);
    assert_eq!(
        notes_painted(&ui).count(),
        0,
        "the note's pitch has scrolled out"
    );
    assert_eq!(stems(&ui).map(|stem| stem.rect).collect::<Vec<_>>(), zoomed);
}

#[test]
fn selected_stems_draw_last_and_win_hover_and_press_ties() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "96"]);
    execute(&handle, "note add", &["t1", "D4", "2", "1", "--vel", "127"]);
    execute(
        &handle,
        "note add",
        &["t1", "C#4", "2.0625", "1", "--vel", "64"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    assert!(has_label(&ui, "vel"));
    let palette = Palette::default();
    let selected_fill = palette.mix(palette.track_colour("t1"), 0.40 + 0.60 * 95.0 / 126.0);
    let note = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(note) if note.fill == selected_fill && note.rect.width() > 3.0 => {
                assert!(clipped.clip_rect.contains(note.rect.center()));
                Some(note.rect)
            }
            _ => None,
        })
        .unwrap();
    click(&mut ui, note.center());
    let selected = stems(&ui).last().unwrap();
    assert_eq!(selected.fill, selected_fill);
    assert_eq!(selected.stroke.color, Color32::from_gray(0xe6));
    assert!(selected.stroke.width > 0.0);
    let rect = selected.rect;
    let at = pos2(rect.left() - 4.0, rect.center().y);
    ui.hover_at(at);
    ui.step();
    assert!(has_label(&ui, "vel 96"));
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(stem) if stem.rect == rect
            && stem.stroke.color == palette.accent() && stem.stroke.width > 0.0)
    }));
    ui.hover_at(at - vec2(1.0, 0.0));
    ui.step();
    assert!(has_label(&ui, "vel"));
    ui.hover_at(at + vec2(7.0, 0.0));
    ui.step();
    assert!(
        has_label(&ui, "vel 64"),
        "the nearest start beats selection"
    );

    let to = at - vec2(0.0, 20.0);
    press(&mut ui, at);
    point(&mut ui, to);
    release(&mut ui, to);
    assert_eq!(velocities(&handle), [116, 127, 64]);
}

#[test]
fn bare_v_toggles_the_lane_without_editing_the_project() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    execute(&handle, "note add", &["t1", "C4", "2", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let baseline = handle.status();
    let (shown, note) = grid_and_note(&ui);
    assert!(has_label(&ui, "vel"));
    ui.key_press_modifiers(Modifiers::SHIFT, Key::V);
    ui.step();
    assert!(has_label(&ui, "vel"));

    ui.key_press(Key::V);
    ui.step();
    let (hidden, same_note) = grid_and_note(&ui);
    assert_eq!(note, same_note);
    assert!((hidden.bottom() - roll_bounds(&ui).bottom()).abs() < 0.01);
    assert!(!has_label(&ui, "vel"));
    assert_eq!(stems(&ui).count(), 0);

    ui.key_press(Key::V);
    ui.step();
    assert_eq!(grid_and_note(&ui).0, shown);
    assert!(has_label(&ui, "vel"));
    assert_eq!(stems(&ui).count(), 1);
    let status = handle.status();
    assert_eq!(status.revision, baseline.revision);
    assert_eq!(status.undo_depth, baseline.undo_depth);
}
