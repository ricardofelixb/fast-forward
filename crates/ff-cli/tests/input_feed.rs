//! Check capture diagnostics through the live command adapter, without hardware.
#![forbid(unsafe_code)]

#[path = "support/live.rs"]
mod live;

use std::{path::Path, sync::mpsc, thread};

use ff_engine::{
    Session,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat,
        InputSamples, OpenedInput,
    },
    ipc,
};
use insta_cmd::assert_cmd_snapshot;
use serde_json::Value;

const MIC: &str = "test:routed";

struct Input(mpsc::SyncSender<(InputSamples, InputErrors)>);

impl InputBackend for Input {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok(vec![InputDevice {
            id: MIC.into(),
            name: "Microphone".into(),
        }])
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        if id != MIC {
            return Err(InputFailure::NotFound);
        }
        OpenedInput::start(
            InputConfig {
                channels: 1,
                sample_rate_hz: 44_100,
                format: InputFormat::F32,
            },
            |mut samples, errors| {
                samples.f32(&[0.0]);
                self.0
                    .send((samples, errors))
                    .map_err(|_disconnected| InputFailure::Stream)
            },
        )
    }
}

fn success(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = live::run(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn input_status_distinguishes_known_drops_from_xruns_after_loss() {
    let temp = live::dirs();
    let root = temp.path();
    let server = ipc::Server::bind(&root.join("run/fast-forward/ff.sock")).unwrap();
    let (send, receive) = mpsc::sync_channel(1);
    let session = Session::start_with_input(None, false, Input(send)).unwrap();
    let client = session.clone();
    let server = thread::spawn(move || server.run(&session));
    success(root, &["track", "add", "voice"]);
    success(root, &["track", "input", "t1", "1"]);
    success(root, &["input", "select", MIC]);
    let reader = client.attach_input("t1").unwrap();
    let generation = reader.snapshot().unwrap().generation;
    let (mut samples, errors) = receive.recv().unwrap();
    samples.f32(&vec![0.25; 8200]);
    errors.report(InputFailure::Xrun);
    errors.report(InputFailure::Disconnected);

    let status: Value =
        serde_json::from_slice(&success(root, &["input", "status", "--json"])).unwrap();
    let after_loss = status["generation"].as_u64().unwrap();
    assert!(after_loss > generation);
    assert_eq!(status["reason"], "disconnected");
    assert_eq!(status["dropped_frames"], 8);
    assert_eq!(status["xruns"], 1);
    let overall: Value = serde_json::from_slice(&success(root, &["status", "--json"])).unwrap();
    assert_eq!(overall["input"], status);
    let text = String::from_utf8(success(root, &["input", "status"])).unwrap();
    assert!(
        text.lines().any(|line| line
            == format!("  Capture: generation {after_loss}, dropped frames: 8, xruns: 1")),
        "{text}"
    );
    success(root, &["quit", "--force"]);
    server.join().unwrap().unwrap();
}

#[test]
fn input_status_reports_zero_diagnostics_before_any_capture() {
    let temp = live::dirs();
    let root = temp.path();
    let _live = live::Live::start(root);
    let text = String::from_utf8(success(root, &["input", "status"])).unwrap();
    assert!(text.contains("  Capture: generation 0, dropped frames: 0, xruns: 0\n"));
}

fn error(root: &Path, args: &[&str]) -> Value {
    let output = live::run(root, args);
    assert_eq!(output.status.code(), Some(1), "{args:?}");
    assert_eq!(output.stdout.as_slice(), b"");
    let value: Value = serde_json::from_slice(&output.stderr).expect("typed error JSON");
    assert_ne!(
        value["error"]["hint"].as_str().expect("actionable hint"),
        ""
    );
    value["error"]["code"].clone()
}

fn hum_snapshot(root: &Path, args: &[&str]) -> std::process::Command {
    let mut cmd = live::ff(root, "client", args);
    cmd.env("XDG_RUNTIME_DIR", "../run");
    cmd
}

#[test]
fn hum_cli_refuses_disk_mode_and_no_audio_without_opening_capture() {
    let temp = live::dirs();
    let root = temp.path();
    for verb in ["enable", "disable", "status"] {
        assert_eq!(
            error(root, &["-p", "absent.ffp", "hum", verb, "--json"]),
            "hum_live_only"
        );
        assert_eq!(error(root, &["hum", verb, "--json"]), "hum_live_only");
    }
    let _live = live::Live::start(root);
    assert_eq!(error(root, &["hum", "enable", "--json"]), "hum_no_audio");
    assert_cmd_snapshot!("hum_off", hum_snapshot(root, &["hum", "status"]));
}

#[test]
fn hum_cli_reports_the_live_binding_and_requires_an_explicit_ready_route() {
    let temp = live::dirs();
    let root = temp.path();
    let server = ipc::Server::bind(&root.join("run/fast-forward/ff.sock")).unwrap();
    let (send, receive) = mpsc::sync_channel(1);
    let session = Session::start_with_input(None, false, Input(send)).unwrap();
    let client = session.clone();
    let server = thread::spawn(move || server.run(&session));
    assert_eq!(
        error(root, &["hum", "enable", "--json"]),
        "hum_no_note_track"
    );
    success(root, &["track", "add", "voice"]);
    success(root, &["track", "input", "t1", "1"]);
    for _ in 0..3 {
        success(root, &["hum", "status", "--json"]);
        assert_eq!(
            error(root, &["hum", "enable", "--json"]),
            "hum_input_unavailable"
        );
    }
    assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    success(root, &["input", "select", MIC]);
    let (mut samples, errors) = receive.try_recv().unwrap();
    let reader = client.attach_input("t1").unwrap();
    assert_eq!(error(root, &["hum", "enable", "--json"]), "input_busy");
    drop(reader);
    assert_cmd_snapshot!("hum_enable", hum_snapshot(root, &["hum", "enable"]));
    assert_cmd_snapshot!(
        "hum_active_json",
        hum_snapshot(root, &["hum", "status", "--json"])
    );
    samples.f32(&[0.0; 2205]);
    let text = (0..20)
        .find_map(|_| {
            let text = String::from_utf8(success(root, &["hum", "status"])).unwrap();
            text.contains("Too quiet").then_some(text)
        })
        .expect("hum status reports the reason from the latest input");
    assert!(text.contains("Input: -120.0 dBFS; threshold: "), "{text}");
    errors.report(InputFailure::Disconnected);
    assert_cmd_snapshot!("hum_lost", hum_snapshot(root, &["hum", "status"]));
    assert_eq!(
        error(root, &["hum", "enable", "--json"]),
        "hum_input_unavailable"
    );
    assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    success(root, &["quit", "--force"]);
    server.join().unwrap().unwrap();
}
