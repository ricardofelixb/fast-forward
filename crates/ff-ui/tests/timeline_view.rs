//! Geometry of the arrangement grid without a window.
#![forbid(unsafe_code)]

use egui::{Rect, pos2};
use ff_core::Clip;
use ff_ui::timeline::view::View;
use serde_json::json;

fn clip(start: f64, length: f64, loops: u32) -> Clip {
    serde_json::from_value(json!({
        "id": "c1", "start": start, "length": length, "loops": loops, "notes": []
    }))
    .expect("valid clip geometry")
}

#[test]
fn one_cell_per_beat_and_four_beats_per_bar() {
    let view = View::new(8.0);
    assert!((view.x_of(16.0) - view.x_of(0.0) - 128.0).abs() < f32::EPSILON);
    assert!((view.beat_at(view.x_of(16.0)) - 16.0).abs() < f64::EPSILON);
    assert_eq!(View::bar_of(0.0), 1);
    assert_eq!(View::bar_of(15.75), 4);
    assert_eq!(View::bar_of(16.0), 5);
}

#[test]
fn clip_rectangles_fill_one_lane_and_identify_the_first_pass() {
    let view = View::new(8.0);
    let lane = Rect::from_min_max(pos2(10.0, 20.0), pos2(170.0, 38.0));
    let clip = clip(4.0, 4.0, 3);
    let passes = view.clip_rects(&clip, lane).collect::<Vec<_>>();
    let rect = |left, right| Rect::from_min_max(pos2(left, 20.0), pos2(right, 38.0));
    assert_eq!(
        passes,
        [
            (rect(42.0, 74.0), true),
            (rect(74.0, 106.0), false),
            (rect(106.0, 138.0), false)
        ]
    );
}

#[test]
fn passes_are_cut_to_the_visible_beats_and_edge_touches_are_hidden() {
    let mut view = View::new(8.0);
    view.first_beat = 8.0;
    let lane = Rect::from_min_max(pos2(0.0, 20.0), pos2(48.0, 38.0));
    assert!(view.clip_rects(&clip(4.0, 4.0, 1), lane).next().is_none());
    assert!(view.clip_rects(&clip(14.0, 4.0, 1), lane).next().is_none());
    let clip = clip(3.0, 4.0, 3);
    let passes = view.clip_rects(&clip, lane).collect::<Vec<_>>();
    let rect = |left, right| Rect::from_min_max(pos2(left, 20.0), pos2(right, 38.0));
    assert_eq!(
        passes,
        [(rect(0.0, 24.0), false), (rect(24.0, 48.0), false)]
    );
}
