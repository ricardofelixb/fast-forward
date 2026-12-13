//! The ruler and grid as painted by the real window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the arrangement, not the piano roll"
)]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, Shape, vec2,
};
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
        .filter(|rect| rect.left() > track.left() && rect.top() < track.top())
        // The transport buttons share this fill; the ruler spans the timeline.
        .max_by(|a, b| a.width().total_cmp(&b.width()))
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
fn bar_labels_thin_without_touching_or_overlapping_at_any_zoom() {
    let handle = session();
    let mut ui = frame(&handle);
    ui.key_press(Key::Tab);
    ui.step();
    zoom(&mut ui, Key::Equals);
    for stride in [1, 1, 2, 4] {
        let numbers = labels(&ui);
        assert!(numbers.len() >= 8, "{numbers:?}");
        assert!(
            numbers
                .iter()
                .zip((1..).step_by(stride))
                .all(|((bar, _), expected)| *bar == expected),
            "expected stride {stride}: {numbers:?}"
        );
        assert!(
            numbers
                .windows(2)
                .all(|pair| pair[0].1.right() < pair[1].1.left())
        );
        zoom(&mut ui, Key::Minus);
    }
}

#[test]
fn bar_labels_stay_visible_in_a_short_window() {
    let handle = session();
    let mut ui = frame(&handle);
    let bar_numbers =
        |ui: &Window| -> Vec<u64> { labels(ui).into_iter().map(|(bar, _)| bar).collect() };
    let expected = bar_numbers(&ui);
    assert!(expected.len() > 1);

    ui.set_size(vec2(940.0, 180.0));
    ui.step();
    assert_eq!(bar_numbers(&ui), expected);
}

#[test]
fn bar_ticks_are_short_and_track_grid_emphasizes_the_labelled_bars() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    ui.key_press(Key::Tab);
    ui.step();
    zoom(&mut ui, Key::Minus);
    zoom(&mut ui, Key::Minus);
    let time_ruler = ruler(&ui);
    let lane_height = ui.get_by_label_contains("t1 ").rect().height();
    ui.hover_at(time_ruler.center());
    for (delta, scale) in [(-100.0, 0.5), (100.0, 2.0)] {
        ui.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, delta),
            modifiers: Modifiers::ALT,
            source: MouseWheelSource::Wheel,
            phase: egui::TouchPhase::Move,
        });
        ui.run_steps(2);
        assert_eq!(ruler(&ui), time_ruler);
        let lane = ui.get_by_label_contains("t1 ").rect();
        assert!((lane.height() - scale * lane_height).abs() < 0.01);
        assert_ticks_and_grid(&ui);
    }
}

fn assert_ticks_and_grid(ui: &Window) {
    let ruler = ruler(ui);
    let labels = labels(ui);
    let first = ui.get_by_label_contains("t1 ").rect();
    let second = ui.get_by_label_contains("t2 ").rect();
    let style = Palette::default().visuals();
    let muted = style.window_stroke.color;
    let lanes = ruler.left_bottom();
    let dark_fills: Vec<_> = fills(ui, style.faint_bg_color)
        .filter(|rect| rect.left() >= lanes.x && rect.top() >= lanes.y)
        .collect();
    assert_eq!(dark_fills.len(), 1, "only the first track has a dark fill");
    assert!((dark_fills[0].bottom() - first.bottom()).abs() < 0.01);

    let mut ticks: Vec<_> = [muted, style.weak_text_color()]
        .into_iter()
        .flat_map(|color| vertical_lines(ui, color))
        .filter(|[top, bottom]| ruler.contains(*top) && (bottom.y - ruler.bottom()).abs() < 0.01)
        .collect();
    ticks.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
    assert!(ticks.len() > 4 * (labels.len() - 1));
    let short = ticks[1][1].y - ticks[1][0].y;
    let tall = ticks[0][1].y - ticks[0][0].y;
    assert!(0.0 < short && short < tall && tall < ruler.height() / 3.0);

    let mut lines: Vec<_> = ui
        .output()
        .shapes
        .iter()
        .filter_map(|shape| {
            if let Shape::LineSegment {
                points: [top, bottom],
                stroke,
            } = shape.shape
                && (top.y - ruler.bottom()).abs() < 0.01
                && (bottom.y - second.bottom()).abs() < 0.01
                && (top.x - bottom.x).abs() < 0.01
            {
                return Some((top.x, stroke.color));
            }
            None
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(ticks.len(), lines.len());
    let minor = lines[1].1;
    let major = lines[0].1;
    assert!(minor.a() > 0 && minor.a() < major.a() && major.a() < muted.gamma_multiply(0.35).a());
    let spacing = ticks[1][0].x - ticks[0][0].x;
    for (index, ([top, bottom], (line, color))) in ticks.into_iter().zip(lines).enumerate() {
        assert!((top.x - (ruler.left() + spacing * index as f32)).abs() < 0.01);
        assert!((top.x - line).abs() < 0.01);
        let labelled = index % 4 == 0;
        assert!((bottom.y - top.y - if labelled { tall } else { short }).abs() < 0.01);
        assert_eq!(color, if labelled { major } else { minor });
    }
    for (bar, label) in labels {
        assert!((label.left() - 4.0 - ruler.left() - spacing * (bar - 1) as f32).abs() < 0.01);
    }
}

#[test]
fn filled_playhead_triangle_meets_the_transport_line() {
    let handle = session();
    execute(&handle, "seek", &["8"]);
    execute(&handle, "insert-marker", &["8"]);
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let style = Palette::default().visuals();
    for (command, color) in [
        (None, style.selection.stroke.color),
        (Some("play"), Color32::from_rgb(95, 215, 135)),
        (Some("record"), style.error_fg_color),
    ] {
        if let Some(command) = command {
            execute(&handle, command, &[]);
            ui.step();
        }
        let marker = ui
            .output()
            .shapes
            .iter()
            .find_map(|shape| {
                if let Shape::Path(path) = &shape.shape
                    && path.fill == color
                    && path.closed
                    && path.points.len() == 3
                    && path.points.iter().all(|&point| ruler.contains(point))
                {
                    return path.points.iter().max_by(|a, b| a.y.total_cmp(&b.y));
                }
                None
            })
            .expect("filled triangle in the ruler");
        assert!((marker.y - ruler.bottom()).abs() < 0.01);
        assert!(
            vertical_lines(&ui, color)
                .any(|[top, bottom]| { (top - *marker).length() < 0.01 && bottom.y > top.y })
        );
    }
}

#[test]
fn transport_lines_stay_within_the_track_rows() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "seek", &["8"]);
    execute(&handle, "insert-marker", &["12"]);
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let palette = Palette::default();
    let first_lane = fills(&ui, palette.visuals().faint_bg_color)
        .find(|rect| {
            (rect.top() - ruler.bottom()).abs() < 0.01
                && (rect.width() - ruler.width()).abs() < 0.01
        })
        .expect("the first track's grid background");
    for has_tracks in [true, false] {
        let bottom = ruler.bottom()
            + if has_tracks {
                2.0 * first_lane.height()
            } else {
                0.0
            };
        for color in [palette.accent(), Color32::from_rgb(95, 215, 215)] {
            let ends = ui.output().shapes.iter().filter_map(|shape| {
                let Shape::LineSegment {
                    points: [start, end],
                    stroke,
                } = shape.shape
                else {
                    return None;
                };
                (stroke.color == color
                    && ruler.x_range().contains(start.x)
                    && (start.x - end.x).abs() < 0.01
                    && end.y > ruler.bottom())
                .then_some(end.y.min(shape.clip_rect.bottom()))
            });
            let end = ends.max_by(f32::total_cmp).unwrap_or(ruler.bottom());
            assert!(
                end <= bottom + 0.01,
                "{color:?} ends at {end}, row at {bottom}"
            );
            if has_tracks {
                assert!(
                    end > bottom - 8.0,
                    "{color:?} does not reach the last track"
                );
            }
        }
        if has_tracks {
            execute(&handle, "track remove", &["t2"]);
            execute(&handle, "track remove", &["t1"]);
            ui.step();
        }
    }
}

#[test]
fn loop_bracket_spans_the_actual_endpoints_only_while_enabled() {
    let handle = session();
    let mut ui = frame(&handle);
    let ruler = ruler(&ui);
    let numbers = labels(&ui);
    let beat_width = (numbers[1].1.left() - numbers[0].1.left()) / 4.0;
    // Non-bar endpoints catch accidental snapping to bar ticks.
    execute(&handle, "loop set", &["9", "18"]);
    let marks = |ui: &Window| -> Vec<[Pos2; 2]> {
        ui.output()
            .shapes
            .iter()
            .filter_map(|shape| match shape.shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == Palette::default().accent()
                        && points.iter().all(|&point| ruler.contains(point)) =>
                {
                    Some(points)
                }
                _ => None,
            })
            .collect()
    };
    let no_marks: [[Pos2; 2]; 0] = [];
    ui.step();
    assert_eq!(marks(&ui), no_marks);
    execute(&handle, "loop on", &[]);
    ui.step();
    let bracket = marks(&ui);
    let [left, right] = bracket
        .iter()
        .find(|[left, right]| right.x > left.x)
        .expect("a horizontal loop bar");
    assert!((left.x - ruler.left() - 9.0 * beat_width).abs() < 0.01);
    assert!((right.x - ruler.left() - 18.0 * beat_width).abs() < 0.01);
    for end in [left, right] {
        assert!(bracket.iter().any(|[top, bottom]| {
            (*top - *end).length() < 0.01
                && (top.x - bottom.x).abs() < 0.01
                && bottom.y > top.y
                && bottom.y < ruler.center().y
        }));
    }
    execute(&handle, "loop off", &[]);
    ui.step();
    assert_eq!(marks(&ui), no_marks);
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
