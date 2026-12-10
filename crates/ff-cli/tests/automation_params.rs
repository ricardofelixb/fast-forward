//! CLAP automation editing through the disk CLI, with and without the plugin.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;

fn run(dir: &Path, args: &[&str]) -> Output {
    home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir)
        .env("CLAP_PATH", "")
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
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

#[test]
fn disk_parameter_lanes_use_saved_ids_and_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("system")).unwrap();
    let plugin = dir.join("system/fixture.clap");
    fs::write(&plugin, []).unwrap();
    let song = dir.join("song.ffp");
    fs::write(
        &song,
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();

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

    fs::remove_file(&plugin).unwrap();
    ok(
        dir,
        &["automation", "set", "t1", "param:Amp/Level", "32", "1"],
    );
    let saved: Value = serde_json::from_slice(&fs::read(song).unwrap()).unwrap();
    assert_eq!(
        saved["tracks"][0]["automation"],
        json!([{
            "target": "param:1", "enabled": true,
            "points": [{"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": 1.0}],
            "param": {"plugin": "ff.fixture", "name": "Level", "module": "Amp",
                      "min": 0.0, "max": 1.0, "default": 1.0, "stepped": false}
        }])
    );

    ok(
        dir,
        &["automation", "move", "t1", "param:01", "32", "--to", "16"],
    );
    ok(dir, &["automation", "enable", "t1", "param:Level", "off"]);
    let listed = ok(
        dir,
        &["automation", "list", "t1", "--target", "param:Amp/Level"],
    );
    assert!(String::from_utf8(listed).unwrap().contains("Amp/Level"));
    ok(dir, &["automation", "remove", "t1", "param:Level", "0"]);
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
    ok(dir, &["automation", "clear", "t1", "param:Amp/Level"]);
    let listed: Value =
        serde_json::from_slice(&ok(dir, &["automation", "list", "t1", "--json"])).unwrap();
    assert_eq!(listed["tracks"][0]["lanes"], json!([]));
}
