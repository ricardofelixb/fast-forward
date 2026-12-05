//! The instrument picker reads and edits the live session.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::Key;
use egui_kittest::kittest::Queryable;
use patch::{execute, frame, press, session};

#[test]
fn b_opens_the_armed_tracks_instruments_in_patch_list_order() {
    let handle = session();
    execute(&handle, "track rename", &["t1", "lead"]);
    execute(&handle, "patch new", &["z-pad"]);
    execute(&handle, "patch new", &["a-pad"]);
    execute(&handle, "track patch", &["t1", "warm-pad"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Instrument  t1 lead");
    ui.get_by_label("Enter choose  Esc close");

    let mut previous_y = 0.0;
    for label in [
        "    init      factory",
        "> * warm-pad  factory",
        "    sub-bass  factory",
        "    pluck     factory",
        "    lead      factory",
        "    keys      factory",
        "    z-pad     project",
        "    a-pad     project",
    ] {
        let y = ui.get_by_label(label).rect().center().y;
        assert!(y > previous_y, "{label} is out of order");
        previous_y = y;
    }
}
