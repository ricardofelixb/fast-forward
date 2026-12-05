//! Manual check against the real default audio device.
#![forbid(unsafe_code)]

use std::{thread, time::Duration};

use ff_core::Project;
use ff_engine::{
    audio::{AudioOptions, AudioOutput},
    live::TransportCommand,
};

#[test]
#[ignore = "requires a running audio server and a default output device"]
fn opens_the_default_device_and_runs_callbacks() {
    let (output, mut input) =
        AudioOutput::open(&Project::new("smoke"), AudioOptions::default()).unwrap();
    assert!(output.status().is_some(), "{:?}", output.reason());
    input.transport(TransportCommand::Play);
    thread::sleep(Duration::from_millis(500));
    assert!(input.status().position > 0.0);
    let status = output.status().unwrap();
    assert_eq!(status.errors, 0, "{status:?}");
}
