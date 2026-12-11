//! CLAP automation editing through the disk CLI, with and without the plugin.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
    thread,
};

use ff_core::Project;
use ff_engine::{Session, ipc::Server};
use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

fn cli(dir: &Path) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir);
    command
        .env("CLAP_PATH", "")
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"));
    command
}

fn run(dir: &Path, args: &[&str]) -> Output {
    cli(dir)
        .args(["-p", "song.ffp"])
        .args(args)
        .output()
        .expect("run disk CLI")
}

fn ok(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn setup(dir: &Path, fixture: &str) {
    fs::create_dir(dir.join("system")).expect("create plugin root in tempdir");
    fs::write(dir.join("system").join(fixture), []).expect("write test plugin marker");
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .expect("write test project in tempdir");
}

fn error(dir: &Path, args: &[&str]) -> Value {
    let output = run(dir, args);
    assert!(!output.status.success(), "{args:?} unexpectedly succeeded");
    serde_json::from_slice::<Value>(&output.stderr).expect("--json error reply")["error"].clone()
}

#[test]
fn level_lane_changes_wav_and_measurement_on_disk_and_in_a_session() {
    if !plugin::in_fixture("level_lane_changes_wav_and_measurement_on_disk_and_in_a_session") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture-live.clap");
    let song = dir.join("song.ffp");
    Project::new("Level ramp").save(&song).unwrap();
    for args in [
        &["track", "add", "keys"][..],
        &["track", "plugin", "t1", "ff.fixture"],
        &["note", "add", "t1", "C4", "0", "32", "--vel", "127"],
        &["automation", "set", "t1", "param:Level", "0", "0"],
        &["automation", "set", "t1", "param:1", "32", "1"],
    ] {
        ok(dir, args);
    }

    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(Some(song), true, no_input::NoInput).unwrap();
    let running = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let check = |flags: &[&str]| {
        let call = |args: &[&str]| {
            let out = cli(dir)
                .args(flags)
                .args(args)
                .arg("--json")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let levels = [("0", "4", "early.wav"), ("28", "32", "late.wav")].map(|(from, to, file)| {
            let range = ["--from", from, "--to", to, "--tail", "0"];
            call(&[&["render", file, "--bits", "32f"][..], &range].concat());
            let measurement = call(&[&["measure", "--track", "t1"][..], &range].concat());
            let peak = hound::WavReader::open(dir.join(file))
                .unwrap()
                .samples::<f32>()
                .map(|sample| sample.expect("read WAV sample").abs())
                .fold(0.0, f32::max);
            (peak, measurement["rms_dbfs"].as_f64().unwrap())
        });
        assert!(levels[0].0 < 0.15 && levels[1].0 > 0.85, "{levels:?}");
        assert!(levels[0].1 < levels[1].1 - 15.0, "{levels:?}");
        levels
    };
    assert_eq!(check(&["-p", "song.ffp"]), check(&[]));
    assert!(cli(dir).arg("quit").output().unwrap().status.success());
    running.join().unwrap();
}

#[test]
fn insert_lane_selectors_and_targets_are_scoped_to_the_track() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture.clap");
    for args in [
        &[
            "track",
            "insert",
            "add",
            "t1",
            "clap",
            "--plugin",
            "ff.effect",
        ][..],
        &["automation", "set", "t1", "i1.param:feedback", "0", "0"],
        &["automation", "set", "t1", "i1.param:1", "16", "0.9"],
        &[
            "automation",
            "move",
            "t1",
            "i1.param:Feedback",
            "16",
            "--to",
            "12",
        ],
        &["automation", "enable", "t1", "i1.param:Feedback", "off"],
    ] {
        ok(dir, args);
    }
    let reply: Value =
        serde_json::from_slice(&ok(dir, &["automation", "targets", "t1", "--json"])).unwrap();
    let inserts: Vec<_> = reply["targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["insert"] == "i1")
        .map(|row| (&row["target"], &row["name"]))
        .collect();
    assert_eq!(
        inserts,
        [
            (&json!("i1.param:1"), &json!("Feedback")),
            (&json!("i1.param:2"), &json!("Mix"))
        ]
    );
    let reply: Value = serde_json::from_slice(&ok(
        dir,
        &[
            "automation",
            "list",
            "t1",
            "--target",
            "i1.param:Feedback",
            "--json",
        ],
    ))
    .unwrap();
    let lane = &reply["tracks"][0]["lanes"][0];
    assert_eq!(lane["target"], "i1.param:1");
    assert_eq!(lane["status"], "off");
    assert_eq!(
        lane["points"],
        json!([{"beat": 0.0, "value": 0.0}, {"beat": 12.0, "value": 0.9}])
    );
    let text = ok(dir, &["automation", "list", "t1"]);
    assert!(
        String::from_utf8(text)
            .unwrap()
            .contains("i1.param:1 (Feedback) off")
    );
    ok(
        dir,
        &["automation", "remove", "t1", "i1.param:feedback", "0"],
    );
    ok(dir, &["track", "insert", "remove", "t1", "i1"]);
    let reply: Value = serde_json::from_slice(&ok(
        dir,
        &[
            "automation",
            "list",
            "t1",
            "--target",
            "i1.param:1",
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(reply["tracks"][0]["lanes"][0]["status"], "unresolved");
    ok(dir, &["automation", "clear", "t1", "i1.param:1"]);
}

#[test]
fn feedback_lane_extends_the_audible_tail_of_later_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture.clap");
    Project::new("Feedback ramp")
        .save(&dir.join("song.ffp"))
        .unwrap();
    for args in [
        &["track", "add", "keys"][..],
        &["track", "plugin", "t1", "ff.fixture"],
        &["note", "add", "t1", "C4", "0", "0.125", "--vel", "127"],
        &["note", "add", "t1", "C4", "16", "0.125", "--vel", "127"],
        &[
            "track",
            "insert",
            "add",
            "t1",
            "clap",
            "--plugin",
            "ff.effect",
        ],
        &["automation", "set", "t1", "i1.param:feedback", "0", "0"],
        &["automation", "set", "t1", "i1.param:feedback", "16", "0.9"],
    ] {
        ok(dir, args);
    }
    // The fixture declares a fixed maximum tail. Measure the signal remaining
    // in equally delayed windows, not the padding implied by that maximum.
    let rms = |from, to| {
        let reply: Value = serde_json::from_slice(&ok(
            dir,
            &[
                "measure", "--track", "t1", "--from", from, "--to", to, "--tail", "0", "--json",
            ],
        ))
        .unwrap();
        reply["rms_dbfs"].as_f64()
    };
    let early = rms("2", "3");
    let late = rms("18", "19");
    assert!(early.is_none_or(|db| db < -90.0), "{early:?}");
    assert!(late.is_some_and(|db| db > -50.0), "{late:?}");
}

#[test]
fn saved_parameter_lane_does_not_hide_ambiguous_names() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture-params.clap");
    ok(
        dir,
        &["track", "plugin", "t1", "ff.fixture.duplicate-names"],
    );
    ok(
        dir,
        &["automation", "set", "t1", "param:Amp/Level", "0", "0"],
    );
    let saved = fs::read(dir.join("song.ffp")).unwrap();
    for args in [
        &["set", "t1", "param:Level", "0", "1"][..],
        &["move", "t1", "param:Level", "0", "--to", "1"],
        &["enable", "t1", "param:Level", "off"],
        &["remove", "t1", "param:Level", "0"],
        &["clear", "t1", "param:Level"],
        &["list", "t1", "--target", "param:Level"],
    ] {
        let args = [&["automation"][..], args, &["--json"]].concat();
        let reply = error(dir, &args);
        assert_eq!(reply["code"], "param_not_unique", "{reply}");
    }
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), saved);
    ok(
        dir,
        &["automation", "set", "t1", "param:Filter/Level", "0", "1"],
    );
}

#[test]
fn replacing_a_plugin_reserves_stale_lane_ids_until_cleared() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture-live.clap");
    ok(dir, &["automation", "set", "t1", "param:Level", "0", "0"]);
    ok(dir, &["track", "plugin", "t1", "ff.fixture.midi"]);

    for selector in ["param:1", "param:Amp/Level"] {
        let reply = error(
            dir,
            &["automation", "set", "t1", selector, "4", "0.5", "--json"],
        );
        assert_eq!(reply["code"], "stale_param_lane", "{reply}");
        assert!(
            reply["hint"]
                .as_str()
                .unwrap()
                .contains("automation clear t1 param:1")
        );
    }
    let reply: Value =
        serde_json::from_slice(&ok(dir, &["automation", "targets", "t1", "--json"])).unwrap();
    assert_eq!(reply["targets"][1]["target"], "param:1");
    assert_eq!(reply["targets"][1]["automated"], true);

    ok(dir, &["automation", "clear", "t1", "param:1"]);
    ok(dir, &["automation", "set", "t1", "param:Level", "4", "0.5"]);
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("song.ffp")).unwrap()).unwrap();
    assert_eq!(
        saved["tracks"][0]["automation"][0]["param"]["plugin"],
        "ff.fixture.midi"
    );
}

#[test]
fn target_discovery_keeps_volume_and_saved_parameters_without_the_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture.clap");
    ok(dir, &["automation", "set", "t1", "param:Level", "0", "0"]);
    let args = ["automation", "targets", "t1", "--json"];
    let before = ok(dir, &args);
    fs::remove_file(dir.join("system/fixture.clap")).unwrap();
    assert_eq!(ok(dir, &args), before);
    for selector in ["param:Level", "param:Amp/Level"] {
        let reply = error(
            dir,
            &["automation", "set", "t1", selector, "4", "0.5", "--json"],
        );
        assert_eq!(reply["code"], "clap_unavailable", "{reply}");
    }

    ok(dir, &["automation", "clear", "t1", "param:1"]);
    let reply: Value = serde_json::from_slice(&ok(dir, &args)).unwrap();
    let targets = reply["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0]["target"], "volume");
}

#[test]
fn disk_parameter_lanes_use_saved_ids_and_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture.clap");

    ok(dir, &["automation", "set", "t1", "param:Level", "0", "0"]);
    let reply: Value =
        serde_json::from_slice(&ok(dir, &["automation", "targets", "t1", "--json"])).unwrap();
    let params: Vec<_> = reply["targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["target"].as_str().unwrap().starts_with("param:"))
        .collect();
    assert_eq!(
        params,
        [
            &json!({"target": "param:1", "name": "Level", "module": "Amp",
                                "min": 0.0, "max": 1.0, "default": 1.0,
                                "stepped": false, "automated": true})
        ]
    );
    for (selector, code) in [
        ("param:Gain", "param_not_automatable"),
        ("param:4294967296", "unknown_param"),
    ] {
        let error = run(
            dir,
            &["automation", "set", "t1", selector, "0", "0", "--json"],
        );
        assert!(!error.status.success());
        let reply: Value = serde_json::from_slice(&error.stderr).unwrap();
        assert_eq!(reply["error"]["code"], code, "{reply}");
    }

    ok(
        dir,
        &["automation", "set", "t1", "param:Amp/Level", "32", "1"],
    );
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("song.ffp")).unwrap()).unwrap();
    assert_eq!(
        saved["tracks"][0]["automation"],
        json!([{
            "target": "param:1", "enabled": true,
            "points": [{"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": 1.0}],
            "param": {"plugin": "ff.fixture", "name": "Level", "module": "Amp",
                      "min": 0.0, "max": 1.0, "default": 1.0, "stepped": false}
        }])
    );

    fs::remove_file(dir.join("system/fixture.clap")).unwrap();
    ok(
        dir,
        &["automation", "move", "t1", "param:01", "32", "--to", "16"],
    );
    ok(dir, &["automation", "enable", "t1", "param:1", "off"]);
    let listed = ok(dir, &["automation", "list", "t1", "--target", "param:1"]);
    assert!(String::from_utf8(listed).unwrap().contains("Amp/Level"));
    ok(dir, &["automation", "remove", "t1", "param:1", "0"]);
    ok(dir, &["track", "patch", "t1", "pad"]);
    let listed: Value = serde_json::from_slice(&ok(
        dir,
        &["automation", "list", "t1", "--target", "param:1", "--json"],
    ))
    .unwrap();
    let lane = &listed["tracks"][0]["lanes"][0];
    assert_eq!(lane["status"], "unresolved");
    assert_eq!(lane["enabled"], false);
    assert_eq!(lane["points"], json!([{"beat": 16.0, "value": 1.0}]));
    ok(dir, &["automation", "clear", "t1", "param:1"]);
    let listed: Value =
        serde_json::from_slice(&ok(dir, &["automation", "list", "t1", "--json"])).unwrap();
    assert_eq!(listed["tracks"][0]["lanes"], json!([]));
}
