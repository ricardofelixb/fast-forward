//! Assign installed instruments through the disk and session command routes.
#![forbid(unsafe_code)]

use std::{
    fs::{self, File},
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "support/live/server.rs"]
mod server;

fn cli(dir: &Path) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir);
    command
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
        .env("CLAP_PATH", "");
    command
}

fn install(dir: &Path) {
    fs::create_dir(dir.join("system")).expect("plugin directory");
    fs::write(dir.join("system/fixture.clap"), []).expect("test-only CLAP entry");
}

fn json_ok(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("CLI returns UTF-8");
    serde_json::from_str(&stdout).expect("CLI returns JSON")
}

#[test]
fn disk_assignment_preserves_the_track_and_renders_notes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    install(dir);
    let song = dir.join("song.ffp");
    let mut saved: Value = serde_json::from_str(include_str!(
        "../../ff-engine/tests/fixtures/plugin-track.ffp"
    ))
    .unwrap();
    saved["tracks"][0]["patch"] = json!({"clap_id":"missing", "state":"AQID"});
    fs::write(&song, saved.to_string()).unwrap();
    let disk = |args: &[&str]| {
        cli(dir)
            .args(["-p", "song.ffp"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    let list = || json_ok(disk(&["track", "list"]));
    let track = || json_ok(disk(&["state"]))["tracks"][0].clone();
    json_ok(disk(&["return", "add", "verb", "--effect", "reverb"]));
    json_ok(disk(&["send", "set", "t1", "r1", "-12"]));
    json_ok(disk(&["automation", "set", "t1", "volume", "0", "-6"]));
    json_ok(disk(&["track", "pan", "t1", "-0.25"]));
    assert_eq!(list()["tracks"][0]["patch"], json!({"clap_id":"missing"}));
    assert_eq!(
        json_ok(disk(&["plugin", "list", "--kind", "instrument"]))["plugins"][0]["id"],
        "ff.fixture"
    );

    let mut expected = track();
    expected["patch"] = json!({"clap_id":"ff.fixture"});
    json_ok(disk(&["track", "plugin", "t1", "ff.fixture"]));
    assert_eq!(track(), expected);
    assert_eq!(list()["tracks"][0]["patch"], expected["patch"]);
    json_ok(disk(&["note", "add", "t1", "E4", "1", "1", "--vel", "72"]));
    json_ok(disk(&["render", "take.wav", "--bits", "32f"]));
    let mut wav = hound::WavReader::open(dir.join("take.wav")).unwrap();
    assert!(wav.samples::<f32>().any(|sample| sample.unwrap() != 0.0));
    assert!(json_ok(disk(&["measure", "--track", "t1"]))["peak_dbfs"].is_number());

    let mut saved: Value = serde_json::from_slice(&fs::read(&song).unwrap()).unwrap();
    saved["tracks"][0]["patch"]["state"] = json!("BAU=");
    fs::write(&song, saved.to_string()).unwrap();
    let before = fs::read(&song).unwrap();
    json_ok(disk(&["track", "plugin", "t1", "ff.fixture"]));
    assert_eq!(fs::read(&song).unwrap(), before);

    json_ok(disk(&["track", "add", "Audio", "--audio"]));
    assert!(list()["tracks"][2].get("patch").is_none());
    let before = fs::read(&song).unwrap();
    for (id, plugin, error) in [
        ("t1", "unknown", "unknown"),
        ("t1", "ff.effect", "ff.effect"),
        ("t99", "ff.fixture", "t99"),
        ("t3", "ff.fixture", "audio track"),
    ] {
        let output = disk(&["track", "plugin", id, plugin]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(error));
        if plugin == "ff.effect" {
            let detail: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(detail["error"]["code"], "clap_instrument_not_found");
        }
        assert_eq!(fs::read(&song).unwrap(), before);
    }
    fs::remove_file(dir.join("system/fixture.clap")).unwrap();
    assert_eq!(
        list()["tracks"][0]["patch"],
        json!({"clap_id":"ff.fixture"})
    );
    json_ok(disk(&["track", "patch", "t1", "factory:init"]));
    assert_eq!(list()["tracks"][0]["patch"], "factory:init");
    json_ok(disk(&["track", "remove", "t2"]));
}

#[test]
fn session_batch_assignment_undoes_and_failed_batch_is_atomic() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    install(dir);
    let mut serve = cli(dir);
    serve.args(["serve", "--no-audio", "--no-midi"]);
    let _live = server::Live::spawn(serve, dir);
    let run = |args: &[&str]| json_ok(cli(dir).args(args).arg("--json").output().unwrap());
    let batch = |lines: &str| {
        let path = dir.join("batch.jsonl");
        fs::write(&path, lines).unwrap();
        cli(dir)
            .args(["batch", "--json"])
            .stdin(File::open(path).unwrap())
            .output()
            .unwrap()
    };
    let list = || run(&["track", "list"]);
    let source = || list()["tracks"][2]["patch"].clone();
    let initial = list();
    let edits = r#"{"cmd":"track add","args":{"name":"Keys"}}
{"cmd":"track plugin","args":{"track":"t3","plugin":"ff.fixture"}}"#;
    assert_eq!(json_ok(batch(edits))["applied"], 2);
    assert_eq!(source(), json!({"clap_id":"ff.fixture"}));
    run(&["undo"]);
    assert_eq!(list(), initial);
    run(&["redo"]);
    assert_eq!(source(), json!({"clap_id":"ff.fixture"}));
    run(&["save", "song.ffp"]);

    let before = run(&["state"]);
    let bytes = fs::read(dir.join("song.ffp")).unwrap();
    let bad = r#"{"cmd":"track patch","args":{"track":"t3","patch":"factory:init"}}
{"cmd":"track plugin","args":{"track":"t3","plugin":"unknown"}}"#;
    let output = batch(bad);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("line 2 (track plugin)"));
    assert_eq!(run(&["state"]), before);
    assert_eq!(run(&["status"])["dirty"], false);
    run(&["save"]);
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), bytes);
}
