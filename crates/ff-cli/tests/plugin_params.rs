//! Read CLAP parameter values through the disk and live CLI routes.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use ff_clap::fixture_edit_gain;
use ff_engine::{Session, ipc::Server};
use no_input::NoInput;
use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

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
    fs::create_dir(dir.join("system")).expect("create a plugin folder");
    fs::write(dir.join("system/fixture.clap"), []).expect("create a mock discovery entry");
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

#[test]
fn disk_gets_one_parameter_or_a_structured_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    json_ok(
        cli(dir)
            .args(["-p", "song.ffp", "track", "add", "Native", "--json"])
            .output()
            .unwrap(),
    );
    let expected = json!({
        "track": "t1", "plugin": "ff.fixture", "param": {
            "id": 1, "name": "Level", "module": "Amp", "min": 0.0, "max": 1.0,
            "default": 1.0, "value": 1.0, "text": "1.00", "flags": ["automatable"]
        }
    });
    for selector in ["1", "level", "Amp/Level"] {
        assert_eq!(
            json_ok(disk(dir, &["get", "t1", selector, "--json"])),
            expected
        );
    }
    assert_eq!(
        stdout(disk(dir, &["get", "t1", "Amp/Level"])),
        b"1  Amp/Level  1 (1.00)  automatable\n"
    );
    for (track, selector, code) in [
        ("t1", "unknown", "unknown_param"),
        ("t2", "Gain", "clap_unavailable"),
        ("t3", "Gain", "not_plugin_track"),
    ] {
        let output = disk(dir, &["get", track, selector, "--json"]);
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], code);
    }
}

#[test]
fn live_get_reads_unsaved_editor_changes() {
    if !plugin::in_fixture("live_get_reads_unsaved_editor_changes") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(None, false, NoInput).unwrap();
    let live = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let run = |args: &[&str]| json_ok(cli(dir).args(args).arg("--json").output().unwrap());
    run(&["track", "add", "Keys"]);
    run(&["track", "plugin", "t1", "ff.fixture"]);
    run(&["save", "song.ffp"]);
    let original = fs::read(dir.join("song.ffp")).unwrap();
    let get = ["plugin", "param", "get", "t1", "Gain"];
    assert_eq!(run(&get)["param"]["value"], 128.0);

    fixture_edit_gain(1, 64, true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while run(&["status"])["dirty"] != true {
        assert!(Instant::now() < deadline, "fixture did not report its edit");
        thread::sleep(Duration::from_millis(10));
    }
    let edited = run(&get);
    assert_eq!(edited["param"]["value"], 64.0);
    assert_eq!(edited["param"]["text"], "64");
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), original);
    assert_eq!(
        run(&[&["-p", "song.ffp"][..], &get].concat())["param"]["value"],
        128.0
    );
    run(&["quit", "--force"]);
    live.join().unwrap();
}
