//! Geometry in roll-local coordinates.
#![forbid(unsafe_code)]

use egui::pos2;
use ff_core::{Clip, Note};
use ff_ui::piano_roll::view::{Hit, View, cursor_range, playhead};

#[test]
fn clip_cursor_range_stops_before_a_neighbor_and_loop_repeats() {
    let plain: Clip = serde_json::from_str(
        r#"{"id":"c1","start":0,"length":4,"loops":1,"audio":null,"notes":[]}"#,
    )
    .unwrap();
    let looped: Clip = serde_json::from_str(
        r#"{"id":"c1","start":0,"length":4,"loops":2,"audio":null,"notes":[]}"#,
    )
    .unwrap();
    assert_eq!(cursor_range(Some(&plain), 0.0, None), 0.0..8.0);
    assert_eq!(cursor_range(Some(&plain), 0.0, Some(8.0)), 0.0..8.0);
    assert_eq!(cursor_range(Some(&plain), 0.0, Some(6.0)), 0.0..6.0);
    assert_eq!(cursor_range(Some(&looped), 4.0, Some(8.0)), 0.0..4.0);
    assert_eq!(cursor_range(None, 4.0, None), 4.0..8.0);
    assert_eq!(cursor_range(None, 4.0, Some(6.0)), 4.0..6.0);
}

#[test]
fn playhead_in_a_repeat_is_drawn_in_the_first_pass() {
    let clip: Clip = serde_json::from_str(
        r#"{"id":"c1","start":0,"length":4,"loops":2,"audio":null,"notes":[]}"#,
    )
    .unwrap();
    assert_eq!(
        [-1.0, 1.0, 4.0, 5.0, 8.0, 9.0].map(|beat| playhead(&clip, beat)),
        [-1.0, 1.0, 0.0, 1.0, 8.0, 9.0]
    );
}

#[test]
fn coordinates_round_trip_after_scrolling_and_zooming() {
    let mut view = View::default();
    for zoom in [0.5, 2.0, 4.0] {
        view.scroll(2.0, -1);
        let anchor = view.beat_at(100.0);
        view.zoom(100.0, zoom);
        assert!((view.beat_at(100.0) - anchor).abs() < 0.00001);
        for offset in [0.0, 0.25, 2.75] {
            let beat = view.first_beat + offset;
            assert!((view.beat_at(view.x_of(beat)) - beat).abs() < 0.00001);
        }
        for pitch in 0..=127 {
            assert_eq!(view.pitch_at(view.y_of(pitch)), pitch);
        }
    }
    view.scroll(-1e9, i16::MIN);
    assert!(view.first_beat.abs() < f64::EPSILON);
    assert_eq!(view.top_pitch, 0);
    view.scroll(0.0, i16::MAX);
    assert_eq!(view.top_pitch, 127);
}

#[test]
fn snap_and_hit_share_the_drawn_geometry() {
    let mut view = View::default();
    view.zoom(0.0, 2.0);
    assert!((view.snap(1.1, true) - 1.0).abs() < f64::EPSILON);
    assert!((view.snap(1.13, true) - 1.25).abs() < f64::EPSILON);
    assert!((view.snap(1.13, false) - 1.13).abs() < f64::EPSILON);
    let note: Note =
        serde_json::from_str(r#"{"id":"n1","pitch":60,"start":0,"length":1,"vel":100}"#).unwrap();
    let notes = [note];
    let y = view.y_of(60) + view.row_height / 2.0;
    assert_eq!(
        view.hit(pos2(10.0, y), &notes),
        Some(Hit {
            index: 0,
            edge: false
        })
    );
    assert_eq!(
        view.hit(pos2(37.0, y), &notes),
        Some(Hit {
            index: 0,
            edge: true
        })
    );
    assert_eq!(view.center(&notes, 240.0), 60);
    assert_eq!(view.center(&[], 240.0), 60);
}
