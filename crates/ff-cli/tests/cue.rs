//! The cue commands never open a device in an isolated no-audio session.

use std::{fs, path::Path, process::Command};

#[path = "support/live/server.rs"]
mod server;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir)
        .args(args);
    command
}

#[test]
fn disk_and_silent_session_return_cue_specific_replies() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    assert!(
        ff(dir, &["project", "new", "song.ffp"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let snapshot = |name: &str, args: &[&str], code: &str| {
        let out = ff(dir, args).output().unwrap();
        assert_eq!(out.status.success(), code.is_empty(), "{out:?}");
        let text = if code.is_empty() {
            out.stdout
        } else {
            out.stderr
        };
        let text = String::from_utf8(text).unwrap();
        if args.contains(&"--json") && !code.is_empty() {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap()["error"]["code"],
                code
            );
        }
        insta::assert_snapshot!(name, text);
    };
    snapshot(
        "disk_json",
        &["-p", "song.ffp", "cue", "enable", "--json"],
        "cue_live_only",
    );
    snapshot(
        "disk_text",
        &["-p", "song.ffp", "cue", "enable"],
        "cue_live_only",
    );
    let _server = server::Live::spawn(
        ff(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"]),
        dir,
    );
    snapshot("enable_no_audio_text", &["cue", "enable"], "input_disabled");
    snapshot(
        "enable_no_audio_json",
        &["cue", "enable", "--gain-db", "20", "--json"],
        "input_disabled",
    );
    for invalid in ["-1", "30.01", "NaN"] {
        let out = ff(dir, &["cue", "enable", "--gain-db", invalid, "--json"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let reply: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(reply["error"]["code"], "invalid_argument");
    }
    snapshot("list_disabled_text", &["cue", "list"], "");
    snapshot("list_disabled_json", &["cue", "list", "--json"], "");
    snapshot(
        "listen_disabled_text",
        &["listen", "--cue", "latest"],
        "cue_disabled",
    );
    snapshot(
        "listen_disabled_json",
        &["listen", "--cue", "latest", "--json"],
        "cue_disabled",
    );
    for flag in ["--from", "--to", "--tail", "--track"] {
        let value = if flag == "--track" { "t1" } else { "1" };
        let out = ff(dir, &["listen", "--cue", "latest", flag, value, "--json"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let reply: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(reply["error"]["code"], "listen_history_master_only");
    }
    assert!(!fs::read_dir(dir).unwrap().any(|entry| {
        entry
            .expect("test dir entry")
            .file_name()
            .to_string_lossy()
            .starts_with("fast-forward-listen-")
    }));
}
