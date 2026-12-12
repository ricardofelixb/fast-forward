//! Geometry of the arrangement grid without a window.
#![forbid(unsafe_code)]

use egui::{Rect, pos2};
use ff_core::{Clip, Track};
use ff_ui::timeline::view::{ClipPart, Hit, Rows, View};
use serde_json::json;

fn clip(start: f64, length: f64, loops: u32) -> Clip {
    serde_json::from_value(json!({
        "id": "c1", "start": start, "length": length, "loops": loops, "audio": null, "notes": []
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
fn label_strides_double_when_the_padded_width_no_longer_fits() {
    let view = View::new(8.0);
    let bar = view.x_of(View::beat_of_bar(2));
    assert_eq!(view.label_stride(bar), 1);
    for stride in [2, 4, 8, 16] {
        let previous_spacing = bar * (stride / 2) as f32;
        assert_eq!(view.label_stride(previous_spacing + 1.0), stride);
    }
}

#[test]
fn clip_rectangles_fill_one_lane_and_identify_the_first_pass() {
    let view = View::new(8.0);
    let lane = Rect::from_min_max(pos2(10.0, 20.0), pos2(170.0, 38.0));
    let mut partial = json!(clip(4.0, 4.0, 3));
    partial["span_ticks"] = json!(9600);
    let clip: Clip = serde_json::from_value(partial).unwrap();
    let passes = view.clip_rects(&clip, lane).collect::<Vec<_>>();
    let rect = |left, right| Rect::from_min_max(pos2(left, 20.0), pos2(right, 38.0));
    assert_eq!(
        passes,
        [
            (rect(42.0, 74.0), true),
            (rect(74.0, 106.0), false),
            (rect(106.0, 122.0), false)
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

#[test]
fn hit_test_distinguishes_the_ruler_empty_lane_and_loop_span() {
    let track: Track = serde_json::from_value(json!({
        "id": "t1", "name": "Lead", "kind": "notes", "patch": "Default", "volume_db": 0.0,
        "muted": false, "pan": 0.0, "soloed": false, "sends": [], "automation": [], "clips": [clip(4.0, 4.0, 2)]
    }))
    .expect("valid track");
    let tracks = [std::sync::Arc::new(track)];
    let view = View::new(8.0);
    let pane = Rect::from_min_max(pos2(10.0, 20.0), pos2(170.0, 56.0));
    let rows = Rows::new(12.0, 24.0);
    let hit = |beat, y| view.hit_test(pane, rows, &tracks, pos2(10.0 + view.x_of(beat), y));
    assert!(matches!(hit(9.0, 29.0), Some(Hit::Ruler { bar: 3 })));
    for (beat, expected) in [
        (7.0, ClipPart::Body),
        (8.0, ClipPart::Body),
        (11.5, ClipPart::RightEdge),
    ] {
        assert!(matches!(hit(beat, 47.0), Some(Hit::Lane {
            index: 0, beat: mapped, clip: Some((clip, part)),
        }) if (mapped - beat).abs() < f64::EPSILON && clip.id() == "c1" && part == expected));
    }
    for beat in [12.0, 14.0] {
        assert!(matches!(hit(beat, 47.0), Some(Hit::Lane {
            index: 0, beat: mapped, clip: None,
        }) if (mapped - beat).abs() < f64::EPSILON));
    }
    assert!(hit(9.0, 57.0).is_none());
}

#[test]
fn zoom_keeps_bar_nine_in_place_and_stops_at_both_limits() {
    let mut view = View::new(8.0);
    let x = view.x_of(View::beat_of_bar(9));
    for scale in [2.0, 4.0, 8.0, 8.0] {
        view.zoom(x, 2.0);
        assert!((view.x_of(View::beat_of_bar(9)) - x).abs() < f32::EPSILON);
        assert!((view.cells_per_beat - scale).abs() < f64::EPSILON);
    }
    for _ in 0..6 {
        view.zoom(x, 0.5);
    }
    assert!((view.cells_per_beat - 0.25).abs() < f64::EPSILON);
}

#[test]
fn revealing_a_bar_only_scrolls_by_the_amount_needed() {
    let mut view = View::new(8.0);
    view.first_beat = 5.0;
    let width = 80.0;
    view.show_bar(2, width);
    assert!((view.first_beat - 4.0).abs() < f64::EPSILON);
    view.show_bar(3, width);
    assert!((view.first_beat - 4.0).abs() < f64::EPSILON);
    view.show_bar(4, width);
    assert!((view.first_beat - 6.0).abs() < f64::EPSILON);
    assert!((view.x_of(View::beat_of_bar(5)) - width).abs() < f32::EPSILON);
}
