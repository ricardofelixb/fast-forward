//! Track headers as painted and operated in a device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not open the piano roll")]
mod roll;

use egui::{Rect, Shape, epaint::TextShape};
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
