//! Run the CLAP parameter, preset and automation workflow on one fixture song.
#![forbid(unsafe_code)]

use std::{fs, path::Path, thread};

use ff_engine::{Session, ipc::Server};
use serde_json::Value;

#[path = "support/home.rs"]
mod home;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

fn cli(dir: &Path, flags: &[&str], args: &[&str]) -> Value {
    let output = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir)
        .env("CLAP_PATH", "")
        .args(flags)
        .args(args)
        .arg("--json")
        .output()
        .expect("run fast-forward");
    assert!(
        output.status.success(),
        "{flags:?} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI returns JSON")
}

#[test]
fn control_a_clap_song_on_disk_and_in_a_session() {
    if !plugin::in_fixture("control_a_clap_song_on_disk_and_in_a_session") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let live = |args: &[&str]| cli(dir, &[], args);
    let disk = |args: &[&str]| cli(dir, &["-p", "song.ffp"], args);
    live(&["project", "new", "song.ffp"]);
    let added = disk(&["track", "add", "Fixture keys"]);
    let track = added["track"].as_str().unwrap();
    disk(&["track", "plugin", track, "ff.fixture"]);
    // Repeat the same phrase in each bar so the level comparison isolates automation.
    for beat in (0..32).step_by(4) {
        disk(&["note", "add", track, "C4", &beat.to_string(), "4"]);
    }

    let listed = disk(&["plugin", "param", "list", track, "--find", "level"]);
    let params = listed["params"].as_array().unwrap();
    assert_eq!(params.len(), 1);
    let level = &params[0];
    let name = level["name"].as_str().unwrap();
    assert_eq!(name, "Level");
    assert_eq!(level["value"], 1.0);
    let get = ["plugin", "param", "get", track, name];
    let set = ["plugin", "param", "set", track, name, "0.5"];
    disk(&set);
    assert_eq!(disk(&get)["param"]["value"], 0.5);

    let listed = disk(&["plugin", "preset", "list", track, "--find", "quiet"]);
    assert_eq!(listed["complete"], true);
    let presets = listed["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 1);
    let preset = presets[0]["name"].as_str().unwrap();
    assert_eq!(preset, "Quiet");
    let load = ["plugin", "preset", "load", track, preset];
    disk(&load);
    assert_eq!(disk(&get)["param"]["value"], 0.25);

    let target = format!("param:{name}");
    disk(&["automation", "set", track, &target, "0", "0"]);
    disk(&["automation", "set", track, &target, "32", "1"]);
    let render = |file| {
        [
            "render", file, "--from", "0", "--to", "32", "--tail", "0", "--bits", "32f",
        ]
    };
    let measure = |from, to| {
        [
            "measure", "--track", track, "--from", from, "--to", to, "--tail", "0",
        ]
    };
    let ranges = [measure("0", "4"), measure("28", "32")];
    assert!(disk(&render("disk.wav"))["peak_dbfs"].is_number());
    let disk_levels = ranges.each_ref().map(|args| disk(args));
    let [early, late] = disk_levels
        .each_ref()
        .map(|m| m["rms_dbfs"].as_f64().unwrap());
    assert!(
        late - early > 15.0,
        "first bar {early} dBFS, last bar {late} dBFS"
    );

    // Disk edits save automatically. Open that saved project on a simulated output clock.
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(None, false, no_input::NoInput).unwrap();
    let serving = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    live(&["open", "song.ffp"]);

    // Disk edits have no shared undo history. Repeat the set and load in the session.
    // Disable the lane so live reads show patch values rather than the playhead value.
    live(&["automation", "enable", track, &target, "off"]);
    live(&set);
    assert_eq!(live(&get)["param"]["value"], 0.5);
    live(&load);
    assert_eq!(live(&get)["param"]["value"], 0.25);
    live(&["undo"]);
    assert_eq!(live(&get)["param"]["value"], 0.5);
    live(&["redo"]);
    assert_eq!(live(&get)["param"]["value"], 0.25);
    live(&["automation", "enable", track, &target, "on"]);

    live(&render("session.wav"));
    assert_eq!(ranges.each_ref().map(|args| live(args)), disk_levels);
    assert!(
        fs::read(dir.join("disk.wav")).unwrap() == fs::read(dir.join("session.wav")).unwrap(),
        "disk and session WAVs differ after redo"
    );
    live(&["save"]);
    live(&["quit"]);
    serving.join().unwrap();
}
