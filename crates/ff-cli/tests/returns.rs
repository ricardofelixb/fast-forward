//! Saved-project mixer queries and return command output.
#![forbid(unsafe_code)]

use std::{fs, process::Command};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

fn ok(command: &mut Command) -> String {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("ff writes UTF-8")
}

#[path = "support/live.rs"]
mod support;

#[test]
fn mixer_lists_ordered_strips_with_sends_and_effects() {
    let root = tempfile::tempdir().unwrap();
    let ff = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
        command
            .current_dir(root.path())
            .env("XDG_RUNTIME_DIR", "run");
        command
    };
    let song = |args: &[&str]| {
        let mut command = ff();
        command.args(["-p", "song.ffp"]).args(args);
        command
    };
    support::project::save_empty(&root.path().join("song.ffp"));
    for args in [
        &["track", "add", "lead"][..],
        &["track", "add", "keys"],
        &["track", "volume", "t1", "-6"],
        &["track", "pan", "t1", "-0.3"],
        &["track", "mute", "t1"],
        &["track", "solo", "t1"],
        &["master", "volume", "-3"],
        &["master", "limiter", "off"],
    ] {
        ok(&mut song(args));
    }
    assert_eq!(
        ok(&mut song(&["return", "add", "verb", "--effect", "reverb"])),
        "Added return r1.\n"
    );
    assert_cmd_snapshot!(
        "invalid_effect",
        song(&["return", "effect", "add", "r1", "osc"])
    );
    ok(&mut song(&["return", "effect", "add", "r1", "delay"]));
    assert_eq!(
        ok(&mut song(&["send", "set", "t1", "r1", "-12"])),
        "Sent t1 to r1 at -12.0 dB.\n"
    );
    ok(&mut song(&["send", "set", "t2", "r1", "-9"]));
    let mixer = || serde_json::from_str::<Value>(&ok(&mut song(&["mixer", "--json"]))).unwrap();
    assert_eq!(
        mixer(),
        json!({
            "master": {"volume_db": -3.0, "limiter": false, "limiter_gain_db": 0.0},
            "tracks": [
                {"id": "t1", "name": "lead", "volume_db": -6.0, "pan": -0.3, "muted": true, "soloed": true,
                 "audible": true, "sends": [{"return": "r1", "level_db": -12.0}]},
                {"id": "t2", "name": "keys", "volume_db": 0.0, "pan": 0.0, "muted": false, "soloed": false,
                 "audible": false, "sends": [{"return": "r1", "level_db": -9.0}]}
            ],
            "returns": [{"id": "r1", "name": "verb", "volume_db": 0.0, "pan": 0.0, "muted": false,
                         "effects": [{"id": "reverb1", "kind": "reverb", "params": {"mix": 1.0}},
                                     {"id": "delay1", "kind": "delay", "params": {}}]}]
        })
    );
    assert_cmd_snapshot!("mixer", song(&["mixer"]));
    ok(&mut song(&["return", "remove", "r1"]));
    let stripped = mixer();
    assert_eq!(stripped["returns"], json!([]));
    assert!(
        stripped["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["sends"] == json!([]))
    );
}

#[test]
fn clap_return_chains_work_on_disk_and_in_live_history() {
    let root = support::dirs();
    let root = root.path();
    let system = root.join("system");
    fs::create_dir(&system).unwrap();
    fs::write(system.join("fixture.clap"), []).unwrap();
    let with_plugins = |mut command: Command| {
        command
            .env("FF_TEST_CLAP_SYSTEM_ROOT", &system)
            .env("CLAP_PATH", "");
        command
    };
    let path = root.join("server/song.ffp");
    support::project::save_empty(&path);
    let disk = |args: &[&str]| {
        with_plugins(support::ff(
            root,
            "server",
            &[&["-p", "song.ffp"], args].concat(),
        ))
    };
    let query = |mut command: Command| -> Value {
        serde_json::from_str(&ok(command.arg("--json"))).unwrap()
    };
    let effects = |command: Command| query(command)["returns"][0]["effects"].clone();
    let edit_chain = |ff: &dyn Fn(&[&str]) -> Command| {
        ok(&mut ff(&["return", "add", "verb", "--effect", "reverb"]));
        for (args, code) in [
            (
                &["add", "r1", "clap", "--plugin", "ff.fixture"][..],
                "clap_effect_not_found",
            ),
            (
                &[
                    "add",
                    "r1",
                    "clap",
                    "--plugin",
                    "ff.effect",
                    "--id",
                    "custom",
                ],
                "clap_effect_id",
            ),
            (&["add", "r1", "clap"], "missing_plugin"),
            (
                &["add", "r1", "delay", "--plugin", "ff.effect"],
                "unexpected_plugin",
            ),
        ] {
            let output = ff(&[&["return", "effect"], args].concat())
                .arg("--json")
                .output()
                .unwrap();
            assert!(!output.status.success(), "{code} unexpectedly succeeded");
            let reply: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(reply["error"]["code"], code);
        }
        assert_eq!(
            query(ff(&[
                "return",
                "effect",
                "add",
                "r1",
                "clap",
                "--plugin",
                "ff.effect"
            ])),
            json!({"return": "r1", "effect": "i1"})
        );
        let original = effects(ff(&["mixer"]));
        assert_eq!(
            original[1],
            json!({"id": "i1", "kind": "clap", "bypassed": false, "plugin": "ff.effect", "state_bytes": 0})
        );
        let output = ff(&["return", "effect", "set", "r1", "i1.mix", "1", "--json"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let reply: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(reply["error"]["code"], "not_native_effect");
        assert!(
            reply["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("plugin param set")
        );
        ok(&mut ff(&[
            "return", "effect", "bypass", "r1", "reverb1", "on",
        ]));
        let bypassed = effects(ff(&["mixer"]));
        assert_eq!(bypassed[0]["bypassed"], true);
        ok(&mut ff(&["return", "effect", "move", "r1", "i1", "1"]));
        assert_eq!(effects(ff(&["mixer"])), json!([original[1], bypassed[0]]));
        assert!(ok(&mut ff(&["mixer"])).contains("reverb1 (bypassed)"));
        (original, bypassed)
    };

    edit_chain(&disk);
    let mut file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    file["returns"][0]["effects"][0]["state"] = json!("AP+A");
    fs::write(&path, file.to_string()).unwrap();
    assert_eq!(
        effects(disk(&["mixer"]))[0],
        json!({"id": "i1", "kind": "clap", "bypassed": false, "plugin": "ff.effect", "state_bytes": 3})
    );
    assert_eq!(query(disk(&["state"]))["returns"], file["returns"]);

    support::project::save_empty(&root.join("server/live.ffp"));
    let serve = support::ff(
        root,
        "server",
        &["serve", "live.ffp", "--no-audio", "--no-midi"],
    );
    let mut server = support::Live::spawn(with_plugins(serve), &root.join("run"));
    let live = |args: &[&str]| support::ff(root, "client", args);
    let (original, bypassed) = edit_chain(&live);
    let moved = effects(live(&["mixer"]));
    ok(&mut live(&["undo"]));
    assert_eq!(effects(live(&["mixer"])), bypassed);
    ok(&mut live(&["undo"]));
    assert_eq!(effects(live(&["mixer"])), original);
    ok(&mut live(&["redo"]));
    ok(&mut live(&["redo"]));
    assert_eq!(effects(live(&["mixer"])), moved);
    ok(&mut live(&["quit", "--force"]));
    assert!(server.0.wait().unwrap().success());
}
