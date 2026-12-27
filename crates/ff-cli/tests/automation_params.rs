//! CLAP automation editing through the disk CLI, with and without the plugin.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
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
        "{args:?}: {}",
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

    let discovered: Value = serde_json::from_slice(&ok(
        dir,
        &["automation", "targets", "t1", "--all", "--json"],
    ))
    .unwrap();
    assert!(
        discovered["targets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["target"] != "hold")
    );
    assert_eq!(
        error(
            dir,
            &["automation", "set", "t1", "hold", "0", "1", "--json"]
        )["code"],
        "unknown_target"
    );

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
fn a_live_batch_is_atomic_across_strips_and_round_trips_through_undo_and_save() {
    if !plugin::in_fixture(
        "a_live_batch_is_atomic_across_strips_and_round_trips_through_undo_and_save",
    ) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture-live.clap");
    ok(dir, &["return", "add", "Throw"]);
    ok(
        dir,
        &[
            "return",
            "effect",
            "add",
            "r1",
            "clap",
            "--plugin",
            "ff.effect",
        ],
    );
    ok(dir, &["master", "effect", "add", "drive"]);
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session =
        Session::start_with_input(Some(dir.join("song.ffp")), true, no_input::NoInput).unwrap();
    let running = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let live = |args: &[&str]| {
        let output = cli(dir).args(args).arg("--json").output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let args = ["automation", "list", "--at", "8"];
    let before = live(&args);
    let edits = concat!(
        "{\"cmd\":\"automation set\",\"args\":{\"track\":\"t1\",\"target\":\"send.r1\",\"beat\":8,\"value\":-6}}\n",
        "{\"cmd\":\"automation set\",\"args\":{\"track\":\"r1\",\"target\":\"i1.param:Feedback\",\"beat\":8,\"value\":0.55}}\n",
        "{\"cmd\":\"automation set\",\"args\":{\"track\":\"master\",\"target\":\"volume\",\"beat\":8,\"value\":-3}}\n",
    );
    let batch = |edits: &str| {
        let file = dir.join("edits.jsonl");
        fs::write(&file, edits).unwrap();
        cli(dir)
            .args(["batch", "--json"])
            .stdin(Stdio::from(fs::File::open(file).unwrap()))
            .output()
            .unwrap()
    };
    let invalid = "{\"cmd\":\"automation set\",\"args\":{\"track\":\"master\",\"target\":\"send.r1\",\"beat\":8,\"value\":0}}";
    assert!(!batch(&format!("{edits}{invalid}")).status.success());
    assert_eq!(live(&args), before);
    let output = batch(edits);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after = live(&args);
    for (owner, target, value) in [
        ("t1", "send.r1", -6.0),
        ("r1", "i1.param:1", 0.55),
        ("master", "volume", -3.0),
    ] {
        let row = after["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == owner)
            .unwrap();
        assert_eq!(row["lanes"][0]["target"], target);
        assert_eq!(row["lanes"][0]["value"], value);
    }
    live(&["undo"]);
    assert_eq!(live(&args), before);
    live(&["redo"]);
    assert_eq!(live(&args), after);
    live(&["save"]);
    let disk = ok(dir, &[&args[..], &["--json"]].concat());
    assert_eq!(serde_json::from_slice::<Value>(&disk).unwrap(), after);
    live(&["quit"]);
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
    let param = reply["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["target"] == "param:1")
        .unwrap();
    assert_eq!(param["automated"], true);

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
    let ids: Vec<_> = targets
        .iter()
        .map(|row| row["target"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["volume", "pan"]);
}

#[test]
fn fixture_descriptors_reach_the_cli_on_every_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    setup(dir, "fixture-params.clap");
    ok(dir, &["return", "add", "Echo"]);
    ok(
        dir,
        &[
            "track",
            "insert",
            "add",
            "t1",
            "clap",
            "--plugin",
            "ff.effect",
        ],
    );
    ok(
        dir,
        &[
            "return",
            "effect",
            "add",
            "r1",
            "clap",
            "--plugin",
            "ff.effect",
        ],
    );
    ok(
        dir,
        &["master", "effect", "add", "clap", "--plugin", "ff.effect"],
    );
    for (owner, instance) in [("t1", "t1"), ("t1", "i1"), ("r1", "i2"), ("master", "i3")] {
        check_descriptors(dir, owner, instance);
    }
    let json = |args: &[&str]| serde_json::from_slice::<Value>(&ok(dir, args)).unwrap();
    ok(dir, &["track", "plugin", "t1", "ff.fixture.read-only"]);
    let listing = json(&["plugin", "param", "list", "t1", "--json"]);
    let param = listing["params"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|flag| flag == "read_only")
        })
        .unwrap();
    let id = param["id"].to_string();
    assert_eq!(
        json(&["plugin", "param", "get", "t1", &id, "--json"])["param"]["value"],
        param["value"]
    );
    assert_eq!(
        error(dir, &["plugin", "param", "set", "t1", &id, "0.5", "--json"])["code"],
        "param_read_only"
    );
}

/// Checks that every fixture parameter on one instance can be read, set and, when eligible, automated.
fn check_descriptors(dir: &Path, owner: &str, instance: &str) {
    let json = |args: &[&str]| serde_json::from_slice::<Value>(&ok(dir, args)).expect("JSON reply");
    let listing = json(&["plugin", "param", "list", instance, "--json"]);
    assert!(
        !listing["params"]
            .as_array()
            .expect("parameter list")
            .is_empty(),
        "{listing}"
    );
    let targets = json(&["automation", "targets", owner, "--json"]);
    for row in listing["params"].as_array().expect("parameter list") {
        let id = row["id"].to_string();
        let target = if owner == instance {
            format!("param:{id}")
        } else {
            format!("{instance}.param:{id}")
        };
        let flags = row["flags"].as_array().expect("parameter flags");
        let has = |flag| flags.iter().any(|value| value == flag);
        let discovered = targets["targets"]
            .as_array()
            .expect("target list")
            .iter()
            .find(|row| row["target"] == target);
        assert_eq!(
            discovered.is_some(),
            has("automatable") && !has("read_only"),
            "{owner} {row}"
        );
        let read = json(&["plugin", "param", "get", instance, &id, "--json"]);
        assert_eq!(read["param"]["value"], row["value"]);
        let value = row["min"].to_string();
        if has("read_only") {
            assert_eq!(
                error(
                    dir,
                    &["plugin", "param", "set", instance, &id, &value, "--json"]
                )["code"],
                "param_read_only"
            );
        } else {
            ok(dir, &["plugin", "param", "set", instance, &id, &value]);
            assert_eq!(
                json(&["plugin", "param", "get", instance, &id, "--json"])["param"]["value"],
                row["min"]
            );
        }
        if let Some(control) = discovered {
            assert_eq!(control["stepped"], has("stepped"));
            ok(dir, &["automation", "set", owner, &target, "0", &value]);
            let lane = json(&[
                "automation",
                "list",
                owner,
                "--target",
                &target,
                "--at",
                "0",
                "--json",
            ]);
            assert_eq!(lane["tracks"][0]["lanes"][0]["value"], row["min"]);
        }
    }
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
