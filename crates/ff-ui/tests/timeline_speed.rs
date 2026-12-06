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

use egui::{Color32, Key, Shape, vec2};
use egui_kittest::Harness;
use ff_core::Command;
use ff_engine::Request;
use ff_ui::App;
use roll::{execute, frame, session};
use track_colours::track_colour;

fn clip_commands(track: u32, clip: u32) -> impl Iterator<Item = Command> {
    let id = format!("t{track}");
    let beat = clip * 4;
    let add = Command::parse_text("clip add", &[&id, &beat.to_string(), "4"]).expect("valid clip");
    let notes = (0..16).map(move |note| {
        let start = (f64::from(beat) + f64::from(note) / 4.0).to_string();
        let pitch = (60 + note).to_string();
        Command::parse_text("note add", &[&id, &pitch, &start, "0.25"]).expect("valid note")
    });
    std::iter::once(add).chain(notes)
}

#[test]
fn dense_arrangement_frame_takes_under_four_milliseconds() {
    let handle = session();
    for _ in 1..32 {
        execute(&handle, "track add", &[]);
    }
    let commands = (1..=32)
        .flat_map(|track| (0..64).flat_map(move |clip| clip_commands(track, clip)))
        .enumerate()
        .map(|(index, command)| (index + 1, command))
        .collect();
    handle.execute(Request::Batch(commands)).result.unwrap();
    let project = handle.snapshot();
    assert_eq!(project.tracks().len(), 32);
    assert!(
        project
            .tracks()
            .iter()
            .all(|track| track.clips().len() == 64
                && track.clips().iter().all(|clip| clip.notes().len() == 16))
    );

    let mut ui = frame(&handle);
    ui.step();
    let colours = ["t1", "t2", "t3", "t4", "t5", "t6"].map(track_colour);
    let visible_strips = ui.output().shapes.iter().filter(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect)
            if colours.contains(&rect.fill)
                && rect.stroke.is_empty()
                && rect.rect.width() > 3.0
                && rect.rect.top() > clipped.clip_rect.top())
    });
    assert!(
        visible_strips.count() > 100,
        "the test must paint a dense set of title strips"
    );

    assert_frame_budget(&mut ui, "clips");

    let lanes = (1..=32).flat_map(|track| {
        (0..64).map(move |point| {
            Command::parse_text(
                "automation set",
                &[
                    &format!("t{track}"),
                    "volume",
                    &(point * 4).to_string(),
                    if point % 2 == 0 { "0" } else { "-48" },
                ],
            )
            .expect("valid point")
        })
    });
    let batch = lanes
        .enumerate()
        .map(|(index, command)| (index + 1, command))
        .collect();
    handle
        .execute(Request::Batch(batch))
        .result
        .expect("dense lanes install");
    ui.key_press(Key::Tab);
    ui.step();
    ui.key_press(Key::E);
    ui.step();
    let visible_points = ui.output().shapes.iter().filter(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect)
            if rect.fill == Color32::from_rgb(255, 95, 87) && rect.rect.size() == vec2(5.0, 5.0))
    });
    assert!(
        visible_points.count() > 100,
        "the test must paint dense lanes"
    );
    assert_frame_budget(&mut ui, "automation");
}

fn assert_frame_budget(ui: &mut Harness<'_, Option<App>>, mode: &str) {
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
        "median {mode} frame: {median:?}"
    );
}
