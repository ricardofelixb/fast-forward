//! Time a representative release frame on a dense arrangement.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "this test times the arrangement, not the piano roll"
)]
mod roll;
#[path = "fixtures/track_colour.rs"]
mod track_colours;

use std::time::{Duration, Instant};

use egui::Shape;
use ff_core::Command;
use ff_engine::Request;
use roll::{execute, frame, session};
use track_colours::track_colour;

#[test]
fn dense_arrangement_frame_takes_under_four_milliseconds() {
    let handle = session();
    for _ in 1..32 {
        execute(&handle, "track add", &[]);
    }
    let commands = (1..=32)
        .flat_map(|track| (0..64).map(move |clip| (track, clip)))
        .enumerate()
        .map(|(index, (track, clip))| {
            let id = format!("t{track}");
            let start = (clip * 4).to_string();
            (
                index + 1,
                Command::parse_text("clip add", &[&id, &start, "4"]).expect("valid clip"),
            )
        })
        .collect();
    handle.execute(Request::Batch(commands)).result.unwrap();
    let project = handle.snapshot();
    assert_eq!(project.tracks().len(), 32);
    assert!(
        project
            .tracks()
            .iter()
            .all(|track| track.clips().len() == 64)
    );

    let mut ui = frame(&handle);
    ui.step();
    let colours = ["t1", "t2", "t3", "t4", "t5", "t6"].map(track_colour);
    let visible = ui.output().shapes.iter().filter(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect)
            if colours.contains(&rect.fill)
                && rect.stroke.is_empty()
                && rect.rect.width() > 3.0
                && rect.rect.top() > clipped.clip_rect.top())
    });
    assert!(
        visible.count() > 100,
        "the test must paint a dense set of clip blocks"
    );

    // Take the median to reduce the effect of context switches on shared machines.
    let mut frames = [(); 9].map(|()| {
        let start = Instant::now();
        ui.step();
        start.elapsed()
    });
    frames.sort_unstable();
    let median = frames[4];
    assert!(
        median < Duration::from_millis(4),
        "median frame: {median:?}"
    );
}
