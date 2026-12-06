//! The ruler and grid as painted by the real window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the arrangement, not the piano roll"
)]
mod roll;

use egui::{Color32, Key, Modifiers, Pos2, Rect, Shape, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn fills(ui: &Window, color: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output().shapes.iter().filter_map(move |shape| {
        if let Shape::Rect(rect) = &shape.shape
            && rect.fill == color
        {
            return Some(rect.rect);
        }
        None
    })
}

fn vertical_lines(ui: &Window, color: Color32) -> impl Iterator<Item = [Pos2; 2]> + '_ {
    ui.output().shapes.iter().filter_map(move |shape| {
        if let Shape::LineSegment { points, stroke } = &shape.shape
            && stroke.color == color
            && (stroke.width - 1.0).abs() < 0.01
            && (points[0].x - points[1].x).abs() < 0.01
        {
            return Some(*points);
        }
        None
    })
}

fn ruler(ui: &Window) -> Rect {
    let track = ui.get_by_label_contains("t1 ").rect();
    fills(ui, Palette::default().visuals().faint_bg_color)
        .find(|rect| rect.left() > track.left() && rect.top() < track.top())
        .expect("the ruler above the timeline lanes")
}

fn labels(ui: &Window) -> Vec<(u64, Rect)> {
    let ruler = ruler(ui);
    ui.output()
        .shapes
        .iter()
        .filter_map(|shape| {
            if let Shape::Text(text) = &shape.shape
                && ruler.contains(text.pos)
            {
                let bar = text.galley.text().parse().ok()?;
                return Some((bar, Rect::from_min_size(text.pos, text.galley.size())));
            }
            None
        })
        .collect()
}

fn zoom(ui: &mut Window, key: Key) {
    ui.key_press_modifiers(Modifiers::CTRL, key);
    ui.step();
}

#[test]
fn labels_have_room_beside_full_height_ticks_and_thin_to_phrase_starts() {
    let handle = session();
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let style = Palette::default().visuals();
    let numbers = labels(&ui);
    assert!(numbers.len() >= 10);
    for (bar, label) in &numbers {
        assert!(
            vertical_lines(&ui, style.weak_text_color()).any(|[top, bottom]| {
                (top.x + 4.0 - label.left()).abs() < 0.01
                    && (top.y - ruler.top()).abs() < 0.01
                    && (bottom.y - ruler.bottom()).abs() < 0.01
            }),
            "bar {bar} has no full-height tick 4 px before its label"
        );
    }
    assert!(
        numbers
            .windows(2)
            .all(|pair| pair[0].1.right() < pair[1].1.left())
    );

    ui.key_press(Key::Tab);
    ui.step();
    zoom(&mut ui, Key::Minus);
    zoom(&mut ui, Key::Minus);
    let numbers = labels(&ui);
    assert!((17..=22).contains(&numbers.len()), "{numbers:?}");
    assert!(
        numbers
            .iter()
            .zip((1..).step_by(4))
            .all(|((bar, _), expected)| *bar == expected)
    );
}

#[test]
fn grid_lines_cross_only_track_rows_with_strong_lines_at_phrase_starts() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let ui = frame(&handle);
    let ruler = ruler(&ui);
    let first = ui.get_by_label_contains("t1 ").rect();
    let second = ui.get_by_label_contains("t2 ").rect();
    let style = Palette::default().visuals();
    let muted = style.window_stroke.color;
    let lanes = ruler.left_bottom();
    let dark_fills: Vec<_> = fills(&ui, style.faint_bg_color)
        .filter(|rect| rect.left() >= lanes.x && rect.top() >= lanes.y)
        .collect();
    assert_eq!(dark_fills.len(), 1, "only the first track has a dark fill");
    assert!((dark_fills[0].bottom() - first.bottom()).abs() < 0.01);

    let mut lines: Vec<_> = [muted, muted.gamma_multiply(0.35)]
        .into_iter()
        .flat_map(|color| {
            vertical_lines(&ui, color)
                .filter(|[top, _]| top.x >= ruler.left() && top.y >= ruler.bottom())
                .map(move |[top, bottom]| (top, bottom, color))
        })
        .collect();
    lines.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    assert!(lines.len() >= 9);
    let spacing = lines[1].0.x - lines[0].0.x;
    for (index, (top, bottom, color)) in lines.into_iter().enumerate() {
        assert!((top.x - (ruler.left() + spacing * index as f32)).abs() < 0.01);
        assert!((top.y - ruler.bottom()).abs() < 0.01);
        assert!((bottom.y - second.bottom()).abs() < 0.01);
        assert_eq!(
            color,
            if index % 4 == 0 {
                muted
            } else {
                muted.gamma_multiply(0.35)
            }
        );
    }
}

#[test]
fn playhead_and_cap_follow_the_transport_state() {
    let handle = session();
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let style = Palette::default().visuals();
    let cap_size = egui::vec2(7.0, 5.0);
    for (command, color) in [
        (None, style.selection.stroke.color),
        (Some("play"), Color32::from_rgb(95, 215, 135)),
        (Some("record"), style.error_fg_color),
    ] {
        if let Some(command) = command {
            execute(&handle, command, &[]);
            ui.step();
        }
        let caps: Vec<_> = fills(&ui, color)
            .filter(|rect| (rect.top() - ruler.top()).abs() < 0.01 && rect.size() == cap_size)
            .collect();
        assert_eq!(caps.len(), 1, "{command:?}");
        assert!(vertical_lines(&ui, color).any(|[top, bottom]| {
            (top - pos2(caps[0].center().x, ruler.top())).length() < 0.01
                && bottom.y > ui.get_by_label_contains("t1 ").rect().bottom()
        }));
    }
}

#[test]
fn loop_marks_span_the_ruler_at_both_actual_ends() {
    let handle = session();
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let numbers = labels(&ui);
    execute(&handle, "loop set", &["8", "16"]);
    execute(&handle, "loop on", &[]);
    ui.step();
    for bar in [3, 5] {
        let (_, label) = numbers.iter().find(|(number, _)| *number == bar).unwrap();
        assert!(
            vertical_lines(&ui, Palette::default().accent()).any(|[top, bottom]| {
                (top.x - (label.left() - 4.0)).abs() < 0.01
                    && (top.y - ruler.top()).abs() < 0.01
                    && (bottom.y - ruler.bottom()).abs() < 0.01
            }),
            "no loop mark at bar {bar}"
        );
    }
}

#[test]
fn beats_get_short_ticks_when_zoomed_in() {
    let handle = session();
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let beats = |ui: &Window| {
        vertical_lines(ui, Palette::default().visuals().window_stroke.color)
            .filter(|[top, bottom]| {
                ruler.contains(*top)
                    && (bottom.y - ruler.bottom()).abs() < 0.01
                    && (bottom.y - top.y - 2.0).abs() < 0.01
            })
            .map(|[top, _]| top.x)
            .collect::<Vec<_>>()
    };
    let no_ticks: [f32; 0] = [];
    assert_eq!(beats(&ui), no_ticks);
    ui.key_press(Key::Tab);
    ui.step();
    zoom(&mut ui, Key::Equals);
    let numbers = labels(&ui);
    let left = numbers[0].1.left() - 4.0;
    let right = numbers[1].1.left() - 4.0;
    let ticks: Vec<_> = beats(&ui)
        .into_iter()
        .filter(|x| *x > left && *x < right)
        .collect();
    assert_eq!(ticks.len(), 3);
    for (index, x) in ticks.into_iter().enumerate() {
        assert!((x - (left + (right - left) * (index + 1) as f32 / 4.0)).abs() < 0.01);
    }
}
