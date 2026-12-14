//! CLI readouts from a device-free live session.
#![forbid(unsafe_code)]

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", ".")
        .args(args);
    command
}

#[path = "support/project.rs"]
mod fixture;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[test]
fn live_meters_list_silent_strips_in_json_and_text() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fixture::save_empty(&dir.join("empty.ffp"));
    let mut server = Server(
        ff(dir, &["serve", "empty.ffp", "--no-audio", "--no-midi"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = server.0.stdout.take().unwrap();
    let (ready, listening) = mpsc::channel();
    thread::spawn(move || {
        let _sent = ready.send(BufReader::new(stdout).lines().next());
    });
    let line = listening
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(line.starts_with("listening "), "{line}");
    for args in [&["track", "add", "lead"][..], &["return", "add", "room"]] {
        let edit = ff(dir, args).output().unwrap();
        assert!(
            edit.status.success(),
            "{}",
            String::from_utf8_lossy(&edit.stderr)
        );
    }
    let out = ff(dir, &["meters", "--json"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meters: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        meters,
        json!({
            "strips": [
                {
                    "id": "t1",
                    "peak_dbfs": null,
                    "left_dbfs": null,
                    "right_dbfs": null,
                    "chain_input": null,
                    "inserts": []
                },
                {
                    "id": "r1",
                    "peak_dbfs": null,
                    "left_dbfs": null,
                    "right_dbfs": null,
                    "chain_input": null,
                    "inserts": []
                }
            ],
            "master": {
                "peak_dbfs": null,
                "left_dbfs": null,
                "right_dbfs": null,
                "reduction_db": 0.0,
                "chain_input": null,
                "inserts": []
            }
        })
    );
    assert_cmd_snapshot!("silent_meters", ff(dir, &["meters"]));

    // Adding inserts in --no-audio keeps chain_input null and inserts empty.
    for args in [
        &["track", "insert", "add", "t1", "eq"][..],
        &["return", "effect", "add", "r1", "compressor"],
        &["master", "effect", "add", "compressor"],
    ] {
        let edit = ff(dir, args).output().unwrap();
        assert!(
            edit.status.success(),
            "{}",
            String::from_utf8_lossy(&edit.stderr)
        );
    }
    let out = ff(dir, &["meters", "--json"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meters_with_inserts: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(meters_with_inserts, meters);
}

#[test]
fn meters_cannot_read_a_saved_project() {
    let tmp = tempfile::tempdir().unwrap();
    let out = ff(tmp.path(), &["-p", "song.ffp", "meters", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let reply: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(
        reply["error"]["message"],
        "meters only works in a running app. Drop -p to use it live."
    );
}
