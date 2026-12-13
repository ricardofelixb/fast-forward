//! Drive playback through the binary without opening an audio device.
#![forbid(unsafe_code)]

use std::{
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

fn ff(runtime: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ff"));
    cmd.env("XDG_RUNTIME_DIR", runtime).args(args);
    cmd
}

fn run(runtime: &Path, args: &[&str]) -> Vec<u8> {
    let output = ff(runtime, args).output().expect("the test binary can run");
    assert!(
        output.status.success(),
        "{:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn cli_controls_the_silent_playhead() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let commands: Value = serde_json::from_slice(&run(root, &["commands", "--json"])).unwrap();
    for name in [
        "play",
        "resume",
        "stop",
        "seek",
        "insert-marker",
        "audio buffer",
    ] {
        assert!(
            commands["commands"].as_array().unwrap().iter().any(|spec| {
                spec["name"] == name && spec["kind"] == "session" && spec["needs_app"] == true
            }),
            "missing {name}"
        );
    }
    let invalid = ff(root, &["serve", "--buffer", "31"]).output().unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("32"));
    let mut server = Server(
        ff(
            root,
            &["serve", "--no-audio", "--no-midi", "--buffer", "32"],
        )
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if ff(root, &["status", "--json"])
            .output()
            .unwrap()
            .status
            .success()
        {
            break;
        }
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "serve exited before readiness"
        );
        assert!(Instant::now() < deadline, "serve did not start");
        thread::sleep(Duration::from_millis(10));
    }
    let status = || -> Value { serde_json::from_slice(&run(root, &["status", "--json"])).unwrap() };
    let initial = status();
    assert!(initial["audio"].is_null());
    assert_eq!(initial["audio_reason"], "disabled by --no-audio");
    let refused = ff(root, &["audio", "buffer", "64", "--json"])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("no audio output stream is open"));
    run(root, &["play"]);
    let first = status();
    assert_eq!(first["transport"]["playing"], true);
    thread::sleep(Duration::from_millis(40));
    let second = status();
    assert!(
        second["transport"]["position"].as_f64().unwrap()
            > first["transport"]["position"].as_f64().unwrap()
    );
    run(root, &["stop"]);
    let stopped = status();
    assert_eq!(stopped["transport"]["playing"], false);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        status()["transport"]["position"],
        stopped["transport"]["position"]
    );
    run(root, &["stop"]);
    assert_eq!(status()["transport"]["position"], 0.0);
    run(root, &["seek", "8"]);
    assert_eq!(status()["transport"]["position"], 8.0);
    run(root, &["insert-marker", "16"]);
    let marked = status();
    assert_eq!(marked["transport"]["insert_marker"], 16.0);
    assert_eq!(marked["transport"]["position"], 8.0);
    run(root, &["resume"]);
    assert!((8.0..12.0).contains(&status()["transport"]["position"].as_f64().unwrap()));
    run(root, &["stop"]);
    run(root, &["play"]);
    assert!((16.0..20.0).contains(&status()["transport"]["position"].as_f64().unwrap()));
    assert_eq!(status()["undo_depth"], 0);
    run(root, &["quit"]);
    assert!(server.0.wait().unwrap().success());
}
