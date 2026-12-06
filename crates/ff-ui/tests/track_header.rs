//! Track headers as painted and operated in a device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not open the piano roll")]
mod roll;

use egui::{Color32, Rect, Shape, epaint::TextShape, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn row_text(ui: &Window, row: Rect) -> impl Iterator<Item = &TextShape> {
    ui.output().shapes.iter().filter_map(move |clipped| {
        let Shape::Text(text) = &clipped.shape else {
            return None;
        };
        row.contains(text.visual_bounding_rect().center())
            .then_some(text)
    })
}

#[test]
fn paints_the_default_id_once_and_keeps_the_full_row_label() {
    let handle = session();
    let mut ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let painted: Vec<_> = row_text(&ui, row).map(|text| text.galley.text()).collect();
    assert_eq!(painted.iter().filter(|&&text| text == "t1").count(), 1);
    assert!(painted.contains(&"init"));

    execute(&handle, "track rename", &["t1", "Bass"]);
    ui.step();
    let row = ui.get_by_label("> t1 Bass  init  +0.0 dB  C").rect();
    let x = |label| {
        row_text(&ui, row)
            .find(|text| text.galley.text() == label)
            .expect("visible header text")
            .pos
            .x
    };
    assert!(x("t1") < x("Bass") && x("Bass") < x("M"));
}

#[test]
fn truncates_a_long_name_before_the_flags() {
    let handle = session();
    execute(&handle, "track rename", &["t1", &"A".repeat(40)]);
    let ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let name = row_text(&ui, row)
        .find(|text| text.galley.rows[0].text().ends_with('…'))
        .unwrap();
    assert!(name.galley.rows[0].text().starts_with('A'));
    let mute = row_text(&ui, row)
        .find(|text| text.galley.text() == "M")
        .unwrap();
    assert!(name.visual_bounding_rect().right() < mute.visual_bounding_rect().left());
}

#[test]
fn replaces_only_the_armed_mark_with_a_red_square_while_recording() {
    let handle = session();
    let mut ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let square = |ui: &Window| {
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect)
                if rect.fill == Color32::from_rgb(255, 95, 87)
                    && rect.rect.size() == vec2(6.0, 6.0)
                    && row.contains_rect(rect.rect))
        })
    };
    execute(&handle, "record", &[]);
    ui.step();
    ui.get_by_label_contains("> t1 ");
    assert!(square(&ui));
    assert!(!row_text(&ui, row).any(|text| text.galley.text() == ">"));

    execute(&handle, "stop", &[]);
    ui.step();
    assert!(!square(&ui));
    assert!(row_text(&ui, row).any(|text| text.galley.text() == ">"));
}

#[test]
fn hints_how_to_add_a_track_and_labels_audio_rows() {
    let handle = session();
    execute(&handle, "track remove", &["t1"]);
    let mut ui = frame(&handle);
    ui.get_by_label("A adds a track");

    execute(&handle, "track add", &["Kick", "--audio"]);
    ui.step();
    assert!(ui.query_by_label("A adds a track").is_none());
    let row = ui.get_by_label_contains("Kick  audio").rect();
    let find = |label| {
        row_text(&ui, row)
            .find(|text| text.galley.text() == label)
            .unwrap()
            .pos
    };
    assert!(find("audio").y > find("Kick").y);
}
