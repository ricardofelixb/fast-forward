//! Read and edit CLAP parameter values through the disk and live CLI routes.
#![forbid(unsafe_code)]

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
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

fn disk_cli(dir: &Path) -> Command {
    let mut command = cli(dir);
    command
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
        .args(["-p", "song.ffp"]);
    command
}

fn disk(dir: &Path, args: &[&str]) -> Output {
    disk_cli(dir)
        .args(["plugin", "param"])
        .args(args)
        .output()
        .expect("run the CLI on disk")
}

fn json_error(output: &Output, code: &str) -> Value {
    assert!(!output.status.success());
    let mut error: Value =
        serde_json::from_slice(&output.stderr).expect("CLI returns a JSON error");
    assert_eq!(error["error"]["code"], code, "{error}");
    error["error"].take()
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
    let reply = |params: Vec<Value>| json!({"target": "t1", "track": "t1", "plugin": "ff.fixture", "params": params});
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
        "target": "t1", "track": "t1", "plugin": "ff.fixture", "param": {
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
    let edited = loop {
        let edited = run(&get);
        // The plugin can mark the session dirty when it requests a flush, before
        // the audio thread applies the value.
        if edited["param"]["value"] == 64.0 && run(&["status"])["dirty"] == true {
            break edited;
        }
        assert!(Instant::now() < deadline, "fixture did not report its edit");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(edited["param"]["text"], "64");
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), original);
    assert_eq!(
        run(&[&["-p", "song.ffp"][..], &get].concat())["param"]["value"],
        128.0
    );
    let level = ["plugin", "param", "get", "t1", "Level"];
    run(&["plugin", "param", "set", "t1", "Level", "0.25"]);
    assert_eq!(run(&get), edited);
    assert_eq!(run(&level)["param"]["value"], 0.25);
    assert_eq!(run(&["status"])["dirty"], true);
    run(&["save"]);
    assert_eq!(run(&["status"])["dirty"], false);
    run(&["undo"]);
    assert_eq!(run(&level)["param"]["value"], 1.0);
    assert_eq!(run(&["status"])["dirty"], true);
    run(&["quit", "--force"]);
    live.join().unwrap();
}

#[test]
fn disk_set_changes_render_and_measure_and_reports_the_previous_value() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    let run = |args: &[&str]| json_ok(disk_cli(dir).args(args).arg("--json").output().unwrap());
    let measure = || {
        run(&["measure", "--track", "t1", "--tail", "0"])["peak_dbfs"]
            .as_f64()
            .unwrap()
    };
    let render = |file| {
        run(&["render", file, "--bits", "32f", "--tail", "0"]);
        hound::WavReader::open(dir.join(file))
            .unwrap()
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let baseline = render("baseline.wav");
    let baseline_db = measure();
    let reply = json_ok(disk(dir, &["set", "t1", "Level", "0.25", "--json"]));
    let get = || json_ok(disk(dir, &["get", "t1", "1", "--json"]));
    assert_eq!(reply["track"], "t1");
    assert_eq!(reply["plugin"], "ff.fixture");
    assert_eq!(reply["previous"], json!({"value": 1.0, "text": "1.00"}));
    assert_eq!(reply["param"]["value"], 0.25);
    assert_eq!(reply["param"], get()["param"]);
    let edited = render("edited.wav");
    assert!(baseline.iter().any(|&sample| sample > 0.0));
    assert_eq!(edited.len(), baseline.len());
    assert!(
        edited
            .iter()
            .zip(baseline)
            .all(|(&sample, before)| { (sample - before * 0.25).abs() <= f32::EPSILON })
    );
    assert!((measure() - baseline_db - 20.0 * 0.25_f64.log10()).abs() < 0.01);

    let reply = json_ok(disk(
        dir,
        &["set", "t1", "Level", "0.5", "--text", "--json"],
    ));
    assert_eq!(reply["previous"], json!({"value": 0.25, "text": "0.25"}));
    assert_eq!(get()["param"]["value"], 0.5);
}

#[test]
fn disk_reads_and_edits_parameters_on_inserts_and_returns() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    let run = |args: &[&str]| json_ok(disk_cli(dir).args(args).arg("--json").output().unwrap());
    run(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect",
    ]);
    run(&["track", "insert", "add", "t1", "eq"]);
    run(&["return", "add"]);
    run(&[
        "return",
        "effect",
        "add",
        "r1",
        "clap",
        "--plugin",
        "ff.effect",
    ]);
    run(&["return", "effect", "add", "r1", "delay"]);
    for (id, owner, owner_id, absent) in [
        ("i1", "track", "t1", "return"),
        ("i3", "return", "r1", "track"),
    ] {
        let reply = json_ok(disk(dir, &["list", id, "--json"]));
        assert_eq!(reply["target"], id);
        assert_eq!(reply[owner], owner_id);
        assert!(reply.get(absent).is_none());
        assert_eq!(reply["plugin"], "ff.effect");
        assert_eq!(reply["params"][0]["name"], "Feedback");
        assert_eq!(reply["params"][1]["name"], "Mix");
        let get = json_ok(disk(dir, &["get", id, "feedback", "--json"]));
        assert_eq!(get["target"], id);
        assert_eq!(get[owner], owner_id);
        assert_eq!(get["param"]["value"], 0.5);
    }
    let measure = || run(&["measure", "--track", "t1"]);
    // The fixture reports a fixed maximum tail to the host. Compare the last
    // audible sample, not the padded duration reported by measure.
    let audible_end = |file| {
        run(&["render", file, "--bits", "32f", "--tail", "4"]);
        hound::WavReader::open(dir.join(file))
            .unwrap()
            .samples::<f32>()
            .enumerate()
            .filter_map(|(index, sample)| (sample.unwrap().abs() > 0.001).then_some(index))
            .last()
            .unwrap()
    };
    let before = measure();
    let before_end = audible_end("before.wav");
    let set = json_ok(disk(dir, &["set", "i1", "feedback", "0.8", "--json"]));
    assert_eq!(set["target"], "i1");
    assert_eq!(set["track"], "t1");
    assert_eq!(set["param"]["value"], 0.8);
    assert_eq!(set["previous"]["value"], 0.5);
    let after = measure();
    assert!(after["rms_dbfs"].as_f64().unwrap() > before["rms_dbfs"].as_f64().unwrap());
    assert!(audible_end("after.wav") > before_end);
    let set_return = json_ok(disk(dir, &["set", "i3", "mix", "0.25", "--json"]));
    assert_eq!(set_return["target"], "i3");
    assert_eq!(set_return["return"], "r1");
    assert!(set_return.get("track").is_none());
    assert_eq!(set_return["param"]["value"], 0.25);
    let error = json_error(
        &disk(dir, &["set", "i1", "feedback", "1", "--json"]),
        "param_range",
    );
    assert_eq!(error["details"], json!({"min": 0.0, "max": 0.9}));
    for (id, code) in [
        ("i2", "not_clap_effect"),
        ("delay1", "not_clap_effect"),
        ("i999", "unknown_plugin_target"),
    ] {
        json_error(&disk(dir, &["list", id, "--json"]), code);
        json_error(&disk(dir, &["set", id, "feedback", "0.8", "--json"]), code);
    }
    fs::remove_file(dir.join("system/fixture.clap")).unwrap();
    json_error(
        &disk(dir, &["get", "i1", "feedback", "--json"]),
        "clap_unavailable",
    );
}

#[test]
fn disk_set_rejects_invalid_edits_without_saving() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    fs::write(dir.join("system/fixture-params.clap"), []).unwrap();
    let song = dir.join("song.ffp");
    let before = fs::read(&song).unwrap();
    for (args, code) in [
        (&["Level", "-0.1"][..], "param_range"),
        (&["Level", "not a level", "--text"], "param_text"),
        (&["missing", "0.5"], "unknown_param"),
    ] {
        let args = [&["set", "t1", "--json"][..], args].concat();
        let error = json_error(&disk(dir, &args), code);
        if code == "param_range" {
            assert_eq!(error["details"], json!({"min": 0.0, "max": 1.0}));
        }
        assert_eq!(fs::read(&song).unwrap(), before);
    }
    json_ok(
        disk_cli(dir)
            .args(["track", "plugin", "t1", "ff.fixture.read-only", "--json"])
            .output()
            .unwrap(),
    );
    let before = fs::read(&song).unwrap();
    json_error(
        &disk(dir, &["set", "t1", "Level", "0.5", "--json"]),
        "param_read_only",
    );
    assert_eq!(fs::read(&song).unwrap(), before);
}

#[test]
fn disk_batch_sets_two_parameters_against_the_working_state() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    disk_song(dir);
    let mut child = disk_cli(dir)
        .args(["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for (param, value) in [("Level", json!(0.25)), ("Gain", json!(64))] {
        writeln!(stdin, "{}", json!({"cmd": "plugin param set", "args": {"track": "t1", "param": param, "value": value}})).unwrap();
    }
    drop(stdin);
    assert_eq!(json_ok(child.wait_with_output().unwrap())["applied"], 2);
    for (param, value) in [("Level", 0.25), ("Gain", 64.0)] {
        assert_eq!(
            json_ok(disk(dir, &["get", "t1", param, "--json"]))["param"]["value"],
            value
        );
    }
}

#[test]
fn no_audio_set_is_undoable_and_persists_after_reopen() {
    if !plugin::in_fixture("no_audio_set_is_undoable_and_persists_after_reopen") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let song = dir.join("song.ffp");
    fs::write(
        &song,
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(Some(song), true, NoInput).unwrap();
    let live = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let run = |args: &[&str]| json_ok(cli(dir).args(args).arg("--json").output().unwrap());
    let level = || run(&["plugin", "param", "get", "t1", "Level"])["param"]["value"].clone();
    run(&["plugin", "param", "set", "t1", "Level", "0.25"]);
    assert_eq!(level(), 0.25);
    assert_eq!(run(&["status"])["dirty"], true);
    run(&["undo"]);
    assert_eq!(level(), 1.0);
    run(&["redo"]);
    assert_eq!(level(), 0.25);
    run(&["save"]);
    assert_eq!(run(&["status"])["dirty"], false);
    run(&["open", "song.ffp", "--no-audio", "--no-midi"]);
    assert_eq!(level(), 0.25);

    // Disk commands have no shared history. Verify the effect undo in this session.
    run(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect",
    ]);
    let measure = || run(&["measure", "--track", "t1"]);
    let before = measure();
    run(&["plugin", "param", "set", "i1", "feedback", "0.8"]);
    assert!(measure()["rms_dbfs"].as_f64().unwrap() > before["rms_dbfs"].as_f64().unwrap());
    run(&["undo"]);
    assert_eq!(measure(), before);
    run(&["save"]);
    run(&["quit"]);
    live.join().unwrap();
}
