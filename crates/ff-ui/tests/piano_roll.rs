//! Live notes appear in the paint output without rebuilding the window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use ff_ui::Palette;
use roll::{execute, focus_roll, frame, notes_painted, session};

#[test]
fn paints_visible_snapshot_notes_and_not_offscreen_notes() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "1004"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1", "--vel", "127"]);
    execute(
        &handle,
        "note add",
        &["t1", "C4", "1000", "1", "--vel", "127"],
    );
    let mut harness = frame(&handle);
    focus_roll(&mut harness);
    assert_eq!(notes_painted(&harness).count(), 1);

    let other = handle.clone();
    execute(&other, "note add", &["t1", "C#4", "2", "1", "--vel", "127"]);
    harness.step();
    assert_eq!(notes_painted(&harness).count(), 2);

    assert!(harness.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Rect(rect)
            if rect.rect.width() > 400.0 && rect.stroke.color == Palette::default().accent())
    }));
}
