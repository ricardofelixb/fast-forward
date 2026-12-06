//! The display-only velocity lane leaves note gestures in the grid.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Color32, Pos2, Rect, Shape, pos2, vec2};
use egui_kittest::Harness;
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

fn press(ui: &mut RollFrame, at: Pos2) {
    ui.hover_at(at);
    ui.step();
    ui.drag_at(at);
    ui.step();
}

fn click(ui: &mut RollFrame, at: Pos2) {
    press(ui, at);
    ui.drop_at(at);
    ui.step();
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
}

#[test]
fn lane_clicks_and_drags_do_not_edit_notes_or_change_the_selection() {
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
