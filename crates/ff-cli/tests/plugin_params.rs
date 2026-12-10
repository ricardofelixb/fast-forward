//! Read CLAP parameter values through the disk and live CLI routes.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;

fn cli(dir: &Path) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir);
    command.env("CLAP_PATH", "");
    command
}

fn stdout(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn json_ok(output: Output) -> Value {
    serde_json::from_slice(&stdout(output)).expect("CLI returns JSON")
}

fn disk_song(dir: &Path) {
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .expect("write fixture project");
}

fn disk(dir: &Path, args: &[&str]) -> Output {
    cli(dir)
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
        .args(["-p", "song.ffp", "plugin", "param"])
        .args(args)
        .output()
        .expect("run the CLI on disk")
}

#[test]
fn disk_lists_parameters_with_values_flags_and_filters() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    fs::create_dir(dir.join("system")).unwrap();
    fs::write(dir.join("system/fixture.clap"), []).unwrap();

    let gain = json!({
        "id": 0, "name": "Gain", "module": "", "min": 0.0, "max": 128.0,
        "default": 128.0, "value": 128.0, "text": "128", "flags": ["stepped"]
    });
    let level = json!({
        "id": 1, "name": "Level", "module": "Amp", "min": 0.0, "max": 1.0,
        "default": 1.0, "value": 1.0, "text": "1.00", "flags": ["automatable"]
    });
    let reply =
        |params: Vec<Value>| json!({"track": "t1", "plugin": "ff.fixture", "params": params});
    assert_eq!(
        json_ok(disk(dir, &["list", "t1", "--json"])),
        reply(vec![gain, level.clone()])
    );
    for args in [
        &["--find", "amp"][..],
        &["--find", "AMP  lev"],
        &["--automatable"],
    ] {
        let args = [&["list", "t1", "--json"][..], args].concat();
        assert_eq!(json_ok(disk(dir, &args)), reply(vec![level.clone()]));
    }
    assert_eq!(
        stdout(disk(dir, &["list", "t1"])),
        b"0  Gain  128 (128)  stepped\n1  Amp/Level  1 (1.00)  automatable\n"
    );
}
