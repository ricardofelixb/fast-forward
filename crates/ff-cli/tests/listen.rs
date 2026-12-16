//! Check temporary listening audio and its report through the CLI.

use std::{path::Path, process::Command};

use hound::{SampleFormat, WavReader, WavSpec};
use serde_json::Value;
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir)
        .args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = ff(dir, args).output().expect("test binary can run");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn listen_measures_the_pcm_it_writes() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    run(
        dir,
        &["-p", "song.ffp", "note", "add", "t1", "C4", "0", "4"],
    );
    let reply: Value = serde_json::from_slice(&run(
        dir,
        &[
            "-p", "song.ffp", "listen", "--from", "0", "--to", "4", "--json",
        ],
    ))
    .unwrap();
    let file = reply["audio"]["file"].as_str().unwrap();
    assert!(Path::new(file).starts_with(dir));
    assert_eq!(
        WavReader::open(file).unwrap().spec(),
        WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        }
    );
    let decoded: Value =
        serde_json::from_slice(&run(dir, &["audio", "measure", file, "--json"])).unwrap();
    for key in ["peak_dbfs", "true_peak_dbtp", "rms_dbfs", "lufs"] {
        assert!(
            (reply["measured"][key].as_f64().unwrap() - decoded[key].as_f64().unwrap()).abs()
                <= 0.05 + 1e-12,
            "{key}"
        );
    }
    std::fs::remove_file(file).unwrap();
}
