//! Inspect source audio without loading a project or opening devices.

use std::{fs, process::Command};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};
use tempfile::tempdir;

#[test]
fn info_reads_relative_paths_without_a_project() {
    let dir = tempdir().unwrap();
    let recordings = dir.path().join("recordings");
    fs::create_dir(&recordings).unwrap();
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ff-engine/tests/fixtures/tone-stereo.flac"
        ),
        recordings.join("tone-stereo.flac"),
    )
    .unwrap();
    let command = || {
        let mut ff = Command::new(env!("CARGO_BIN_EXE_ff"));
        ff.current_dir(dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .args(["audio", "info", "recordings/tone-stereo.flac"]);
        ff
    };
    let output = command().arg("--json").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        info,
        json!({
            "file": "tone-stereo.flac", "format": "flac", "channels": 2,
            "rate": 44_100, "frames": 22_050, "seconds": 0.5,
        })
    );
    assert_cmd_snapshot!("audio_info", command());
}

#[test]
fn unsupported_files_return_a_structured_error() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("kick.aiff"), b"not supported").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .args(["audio", "info", "kick.aiff", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"],
        json!({
            "code": "unsupported_audio",
            "message": "kick.aiff is not a WAV, FLAC, MP3 or Ogg Vorbis file.",
            "hint": "Convert it to WAV or FLAC first.",
        })
    );
}
