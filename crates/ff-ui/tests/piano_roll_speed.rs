//! Time a representative release frame on a dense track.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use std::time::{Duration, Instant};

use ff_core::Command;
use ff_engine::Request;
use roll::{focus_roll, frame, notes_painted, session};

#[test]
fn dense_track_frame_takes_under_four_milliseconds() {
    let handle = session();
    let commands = (0..5000u32)
        .map(|index| {
            let start = (f64::from(index) * 0.0625).to_string();
            let pitch = (48 + index % 24).to_string();
            (
                usize::try_from(index).unwrap() + 1,
                Command::parse_text("note add", &["t1", &pitch, &start, "0.25", "--vel", "127"])
                    .unwrap(),
            )
        })
        .collect();
    handle.execute(Request::Batch(commands)).result.unwrap();
    let mut harness = frame(&handle);
    focus_roll(&mut harness);
    assert_eq!(handle.snapshot().tracks()[0].notes().len(), 5000);
    assert!((1..5000).contains(&notes_painted(&harness).count()));
    // The median excludes context switches on a shared machine.
    let mut frames = [(); 9].map(|()| {
        let start = Instant::now();
        harness.step();
        start.elapsed()
    });
    frames.sort_unstable();
    assert!(
        frames[4] < Duration::from_millis(4),
        "median frame: {:?}",
        frames[4]
    );
}
