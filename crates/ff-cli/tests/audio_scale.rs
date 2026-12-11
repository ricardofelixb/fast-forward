//! Standalone detection of an audio file's key and tuning.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

#[path = "support/tones.rs"]
mod tones;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", ".")
        .args(args)
        .output()
        .expect("ff starts")
}

fn stdout(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn reports_key_tuning_and_ranked_alternatives_without_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::create_dir(path.join("loops")).unwrap();
    tones::write_chords_wav(
        &path.join("loops/em.wav"),
        &[&[52, 59, 67], &[57, 60, 64], &[59, 62, 66], &[52, 59, 67]],
        1.0,
        48_000,
        -12.0,
    );
    let reply: Value = serde_json::from_slice(&stdout(run(
        path,
        &["audio", "scale", "loops/em.wav", "--json"],
    )))
    .unwrap();
    assert_eq!(reply["file"], "em.wav");
    assert_eq!(reply["seconds"], 4.0);
    assert_eq!(reply["root"], "E");
    assert_eq!(reply["mode"], "minor");
    assert_eq!(reply["name"], "E minor");
    let tuning = reply["tuning_cents"].as_i64().unwrap();
    assert!((tuning + 12).abs() <= 4, "{reply}");
    let confidence = reply["confidence"].as_f64().unwrap();
    assert!((0.3..=1.0).contains(&confidence), "{reply}");
    let alternatives = reply["alternatives"].as_array().unwrap();
    assert_eq!(alternatives.len(), 3);
    assert!(
        alternatives
            .iter()
            .all(|key| key["name"].is_string() && key["score"].is_number())
    );
    assert_eq!(reply["chroma"].as_array().unwrap().len(), 12);
    let text = stdout(run(path, &["audio", "scale", "loops/em.wav"]));
    assert_eq!(
        text,
        format!("em.wav: E minor (confidence {confidence:.2}, tuning {tuning} cents)\n").as_bytes()
    );
}

#[test]
fn silence_is_unknown_and_file_errors_match_audio_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    tones::write_chords_wav(&path.join("silent.wav"), &[&[]], 1.0, 48_000, 0.0);
    let reply: Value = serde_json::from_slice(&stdout(run(
        path,
        &["audio", "scale", "silent.wav", "--json"],
    )))
    .unwrap();
    for field in ["root", "mode", "name", "tuning_cents"] {
        assert_eq!(reply.get(field), Some(&Value::Null));
    }
    assert_eq!(reply["confidence"], 0.0);
    assert!(reply.get("chroma").is_none());
    assert_eq!(
        stdout(run(path, &["audio", "scale", "silent.wav"])),
        b"silent.wav: no key detected\n"
    );

    fs::write(path.join("broken.wav"), b"not a WAV").unwrap();
    for file in ["missing.wav", "broken.wav"] {
        let error = |command| {
            let output = run(path, &["audio", command, file, "--json"]);
            assert_eq!(output.status.code(), Some(1));
            serde_json::from_slice::<Value>(&output.stderr).unwrap()
        };
        assert_eq!(error("scale"), error("tempo"));
    }
}
