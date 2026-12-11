//! Geometry and paint in the piano roll.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Key, Modifiers, Rect, Shape, Stroke, StrokeKind, pos2};
use ff_core::{Clip, Note};
use ff_ui::{
    Palette,
    piano_roll::view::{Hit, View, cursor_range, playhead},
};
use roll::{execute, focus_roll, frame, notes_painted, session};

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

#[test]
fn song_scale_changes_grid_rows_and_marks_only_off_scale_notes() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    for (pitch, start) in [("A#3", "0.5"), ("D4", "1.5"), ("D#4", "2.5")] {
        execute(
            &handle,
            "note add",
            &["t1", pitch, start, "0.5", "--vel", "127"],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let palette = Palette::default();
    let visuals = palette.visuals();
    let rows = |ui: &egui_kittest::Harness<'_, _>| {
        let [b_flat, d, d_sharp]: [Rect; 3] =
            notes_painted(ui).collect::<Vec<_>>().try_into().unwrap();
        [b_flat, d, d_sharp].map(|note| {
            ui.output()
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Rect(row)
                        if row.rect.width().to_bits() == clipped.clip_rect.width().to_bits()
                            && row.rect.left() < note.left()
                            && row.rect.y_range() == note.y_range() =>
                    {
                        Some(row.fill)
                    }
                    _ => None,
                })
                .expect("there is a grid row behind the note")
        })
    };
    let plain = [
        visuals.faint_bg_color,
        visuals.panel_fill,
        visuals.faint_bg_color,
    ];
    assert_eq!(rows(&ui), plain);

    execute(&handle, "scale set", &["D", "minor"]);
    ui.step();
    assert_eq!(
        rows(&ui),
        [
            visuals.panel_fill,
            visuals.panel_fill,
            visuals.faint_bg_color
        ]
    );
    let [b_flat, d, d_sharp]: [Rect; 3] =
        notes_painted(&ui).collect::<Vec<_>>().try_into().unwrap();
    let yellow = Stroke::new(2.0, visuals.warn_fg_color);
    let has_warning = |ui: &egui_kittest::Harness<'_, _>, note: Rect| {
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect) if note.contains_rect(rect.rect)
                && rect.stroke == yellow && rect.stroke_kind == StrokeKind::Inside)
        })
    };
    assert!(has_warning(&ui, d_sharp));
    assert!(!has_warning(&ui, b_flat) && !has_warning(&ui, d));
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::LineSegment { points: [a, b], stroke }
            if a.y.to_bits() == d.top().to_bits() && b.y.to_bits() == a.y.to_bits()
                && a.x < d.left() && b.x > d.right() && stroke.color == palette.accent())
    }));

    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.step();
    let selected = Stroke::new(1.0, visuals.text_color());
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.rect == d_sharp
            && rect.fill == palette.track_colour("t1") && rect.stroke == selected)
    }));
    assert!(has_warning(&ui, d_sharp.shrink(1.0)));

    execute(&handle, "kit new", &["key-rack"]);
    execute(&handle, "track patch", &["t1", "key-rack"]);
    ui.step();
    assert_eq!(rows(&ui), plain);
    assert!(notes_painted(&ui).all(|note| !has_warning(&ui, note)));
}
