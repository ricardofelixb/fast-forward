//! The audio clock must work without a device or a `PipeWire` server.
#![forbid(unsafe_code)]

use std::{
    thread,
    time::{Duration, Instant},
};

use ff_core::Project;
use ff_engine::{
    audio::{AudioOptions, AudioOutput},
    live::TransportCommand,
};

#[test]
fn output_accepts_32_through_2048_frames() {
    let project = Project::new("silent");
    for (buffer, accepted) in [(31, false), (32, true), (2048, true), (2049, false)] {
        let result = AudioOutput::open(
            &project,
            AudioOptions {
                no_audio: true,
                buffer,
            },
        );
        assert_eq!(result.is_ok(), accepted, "{buffer} frames");
    }
}

#[test]
fn silent_output_runs_the_clock_at_real_time_pace() {
    let project = Project::new("silent");
    let (audio, mut input) = AudioOutput::open(
        &project,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
    )
    .unwrap();
    assert!(audio.status().is_none());
    assert_eq!(audio.reason(), Some("disabled by --no-audio"));
    input.transport(TransportCommand::Play);
    let start = Instant::now();
    loop {
        if input.status().position >= 0.04 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(input.status().playing);
    assert!(input.status().position <= start.elapsed().as_secs_f64() * 2.0 + 0.05);
}
