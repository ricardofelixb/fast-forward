//! Exercise recording commands without opening audio or MIDI hardware.
#![forbid(unsafe_code)]

use std::{
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

#[path = "support/project.rs"]
mod fixture;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

fn ff(runtime: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.env("XDG_RUNTIME_DIR", runtime).args(args);
    command
}

fn run(runtime: &Path, args: &[&str]) -> Output {
    let output = ff(runtime, args).output().expect("the test binary can run");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn midi_commands_and_recording_work_without_any_devices() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let specs: Value = serde_json::from_slice(&run(root, &["commands", "--json"]).stdout).unwrap();
    for (name, kind) in [
        ("record", "session"),
        ("click on", "session"),
        ("click off", "session"),
        ("count-in on", "session"),
        ("count-in off", "session"),
        ("track arm", "session"),
        ("midi connect", "session"),
        ("midi rescan", "session"),
        ("midi list", "query"),
    ] {
        assert!(
            specs["commands"].as_array().unwrap().iter().any(|spec| {
                spec["name"] == name && spec["kind"] == kind && spec["needs_app"] == true
            }),
            "missing {name}"
        );
    }
    let project = root.join("empty.ffp");
    fixture::save_empty(&project);
    let mut server = Server(
        ff(
            root,
            &[
                "serve",
                project.to_str().unwrap(),
                "--no-audio",
                "--no-midi",
            ],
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
    let status = || -> Value {
        serde_json::from_slice(&run(root, &["status", "--json"]).stdout).expect("JSON status")
    };
    let first = status();
    assert_eq!(first["midi"], Value::Null);
    assert!(first.as_object().unwrap().contains_key("midi"));
    assert_eq!(run(root, &["midi", "list", "--json"]).stdout, b"[]\n");
    run(root, &["midi", "rescan"]);
    let empty = ff(root, &["record"]).output().unwrap();
    assert_eq!(empty.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&empty.stderr)
            .contains("there is no track to record on. Add one with fast-forward track add.")
    );
    run(root, &["track", "add", "lead"]);
    run(root, &["track", "add", "bass"]);
    assert_eq!(status()["armed"], "t1");
    run(root, &["track", "arm", "t2"]);
    run(root, &["click", "on"]);
    assert_eq!(status()["count_in"], false);
    run(root, &["count-in", "on"]);
    assert_eq!(status()["count_in"], true);
    run(root, &["record"]);
    let recording = status();
    assert_eq!(recording["armed"], "t2");
    assert_eq!(recording["click"], true);
    assert_eq!(recording["recording"], true);
    assert_eq!(recording["transport"]["playing"], false);
    run(root, &["stop"]);
    let stopped = status();
    assert_eq!(stopped["recording"], false);
    assert_eq!(stopped["transport"]["playing"], false);
    assert_eq!(stopped["undo_depth"], 2);
    let path = root.join("saved.ffp");
    let path = path.to_str().unwrap();
    run(root, &["save", path]);
    run(root, &["open", path, "--no-midi"]);
    let opened = status();
    assert_eq!(opened["armed"], "t1");
    assert_eq!(opened["click"], true);
    assert_eq!(opened["count_in"], true);
    assert_eq!(opened["midi"], Value::Null);
    run(root, &["count-in", "off"]);
    assert_eq!(status()["count_in"], false);
    run(root, &["quit"]);
    assert!(server.0.wait().unwrap().success());
}
