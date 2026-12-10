//! List CLAP presets on disk and poll the shared index in a live session.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use ff_engine::{Session, ipc::Server};
use no_input::NoInput;
use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "support/live/server.rs"]
mod live_server;
#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

fn cli(dir: &Path) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir);
    command.env("CLAP_PATH", "");
    command
}

fn read(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI returns JSON")
}

fn listed(name: &str, reference: &str, collection: &str) -> Value {
    json!({"name": name, "ref": reference, "category": "Dynamics", "collection": collection,
        "location": "plugin", "features": ["Dynamics"], "factory": true, "user": false,
        "source": "discovery"})
}

fn reply(presets: &[Value], supported: bool, complete: bool) -> Value {
    json!({"target": "t1", "track": "t1", "plugin": "ff.fixture", "supported": supported,
        "complete": complete, "skipped": 0, "folder": null, "presets": presets})
}

#[test]
fn preset_folder_preferences_work_without_a_session() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let folder = dir.join("presets");
    fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let run = |args: &[&str]| {
        cli(dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    let set = [
        "plugin",
        "preset",
        "folder",
        "set",
        "ff.fixture.folder",
        "./presets",
    ];
    let list = ["plugin", "preset", "folder", "list"];
    let remove = ["plugin", "preset", "folder", "remove", "ff.fixture.folder"];
    let registration = json!({"plugin": "ff.fixture.folder", "folder": folder});
    assert_eq!(read(&run(&set)), registration);
    let settings = dir.join("config/fast-forward/preset-folders.json");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&settings).unwrap()).unwrap(),
        json!({"version": 1, "folders": {"ff.fixture.folder": folder}})
    );
    assert_eq!(
        read(&run(&list)),
        json!({"folders": [{
            "plugin": "ff.fixture.folder", "folder": folder, "exists": true
        }]})
    );
    read(&run(&["project", "new", "song.ffp"]));
    fs::remove_dir(&folder).unwrap();
    assert_eq!(
        read(&run(&[&["-p", "song.ffp"], &list[..]].concat()))["folders"][0]["exists"],
        false
    );
    assert_eq!(read(&run(&remove)), registration);
    for (output, code) in [
        (run(&set), "preset_folder_missing"),
        (run(&remove), "unknown_preset_folder"),
    ] {
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], code);
    }
    fs::write(settings, "not json").unwrap();
    let result = read(&run(&list));
    assert_eq!(result["folders"], json!([]));
    assert!(
        result["warnings"][0]
            .as_str()
            .unwrap()
            .contains("preset-folders.json")
    );
}

const REGISTER: [&str; 6] = [
    "plugin",
    "preset",
    "folder",
    "set",
    "ff.fixture.folder",
    "./presets",
];
const LIST: [&str; 4] = ["plugin", "preset", "list", "t1"];

/// Writes a `ff.fixture.folder` song, its fixture library and a preset folder.
fn folder_song(dir: &Path) -> PathBuf {
    let system = dir.join("system");
    fs::create_dir(&system).expect("the temporary fixture is writable");
    fs::write(system.join("fixture-folder.clap"), []).expect("the temporary fixture is writable");
    let presets = dir.join("presets");
    fs::create_dir(&presets).expect("the temporary fixture is writable");
    fs::write(
        presets.join("Warm.ffpreset"),
        "Warm\nff.fixture.folder\n0.5",
    )
    .expect("the temporary fixture is writable");
    fs::write(
        presets.join("Wide.ffpreset"),
        "Wide\nff.effect.folder\n0.85",
    )
    .expect("the temporary fixture is writable");
    fs::write(presets.join("Readme.txt"), "Not a preset")
        .expect("the temporary fixture is writable");
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .expect("the temporary fixture is writable");
    let mut track = folder_cli(dir);
    read(
        &track
            .args([
                "-p",
                "song.ffp",
                "track",
                "plugin",
                "t1",
                "ff.fixture.folder",
                "--json",
            ])
            .output()
            .expect("the CLI starts"),
    );
    presets
}

fn folder_cli(dir: &Path) -> Command {
    let mut command = cli(dir);
    command
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"));
    command
}

fn error_message(output: &Output, code: &str) -> String {
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stderr).expect("CLI errors are JSON");
    assert_eq!(result["error"]["code"], code, "{result}");
    result["error"]["message"]
        .as_str()
        .expect("errors have a message")
        .to_owned()
}

#[test]
fn folder_presets_list_and_load_on_disk() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let presets = folder_song(dir);
    let disk = |args: &[&str]| {
        let mut command = folder_cli(dir);
        command
            .args(["-p", "song.ffp"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    assert_eq!(read(&disk(&LIST))["supported"], false);
    error_message(
        &disk(&["plugin", "preset", "load", "t1", "warm"]),
        "presets_unsupported",
    );
    read(&disk(&REGISTER));
    let selected = read(&disk(&[&LIST[..], &["--find", "warm"]].concat()));
    assert_eq!(selected["supported"], true);
    assert_eq!(selected["folder"], json!(presets));
    assert_eq!(
        selected["presets"],
        json!([{
            "name": "Warm", "ref": presets.join("Warm.ffpreset"), "category": "", "collection": "presets",
            "location": "file", "features": [], "factory": false, "user": false, "source": "folder"
        }])
    );
    let readme = disk(&["plugin", "preset", "load", "t1", "Readme"]);
    assert_eq!(
        error_message(&readme, "preset_load_failed"),
        "invalid fixture preset level"
    );
    read(&disk(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect.folder",
    ]));
    read(&disk(
        &[&REGISTER[..4], &["ff.effect.folder", "./presets"]].concat(),
    ));
    let measure = ["measure", "--track", "t1"];
    let tail = || {
        let energy = |output: Output| {
            let m = read(&output);
            10_f64.powf(m["rms_dbfs"].as_f64().unwrap() / 10.0) * m["duration_s"].as_f64().unwrap()
        };
        energy(disk(&measure)) - energy(disk(&[&measure[..], &["--tail", "0"]].concat()))
    };
    let before = tail();
    read(&disk(&["plugin", "preset", "load", "i1", "wide"]));
    assert!(tail() > before);
}

#[test]
fn folder_presets_load_and_refresh_in_a_live_session() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    folder_song(dir);
    let mut serve = folder_cli(dir);
    serve.args(["serve", "song.ffp", "--no-audio", "--no-midi"]);
    let mut live = live_server::Live::spawn(serve, dir);
    let run = |args: &[&str]| read(&folder_cli(dir).args(args).arg("--json").output().unwrap());
    let measure = ["measure", "--track", "t1"];
    assert_eq!(run(&LIST)["supported"], false);
    run(&REGISTER);
    assert_eq!(run(&LIST)["presets"].as_array().unwrap().len(), 3);
    let before = run(&measure);
    run(&["plugin", "preset", "load", "t1", "warm"]);
    assert!(run(&measure)["peak_dbfs"].as_f64().unwrap() < before["peak_dbfs"].as_f64().unwrap());
    run(&["undo"]);
    assert_eq!(run(&measure), before);

    let fresh = dir.join("other");
    fs::create_dir(&fresh).unwrap();
    fs::write(
        fresh.join("Fresh.ffpreset"),
        "Fresh\nff.fixture.folder\n0.25",
    )
    .unwrap();
    let depth = run(&["status"])["undo_depth"].clone();
    run(&[&REGISTER[..5], &["./other"]].concat());
    let poll = run(&[&LIST[..], &["--no-wait"]].concat());
    assert_eq!(poll["complete"], false);
    assert_eq!(poll["folder"], json!(fresh));
    assert_eq!(run(&LIST)["presets"][0]["name"], "Fresh");
    fs::write(fresh.join("New.ffpreset"), "New\nff.fixture.folder\n0.75").unwrap();
    assert_eq!(run(&LIST)["presets"].as_array().unwrap().len(), 1);
    run(&[&REGISTER[..5], &["./other"]].concat());
    assert_eq!(run(&LIST)["presets"].as_array().unwrap().len(), 2);
    run(&["plugin", "preset", "folder", "remove", "ff.fixture.folder"]);
    assert_eq!(run(&LIST)["supported"], false);
    assert_eq!(run(&["status"])["undo_depth"], depth);
    run(&["quit", "--force"]);
    assert!(live.0.wait().unwrap().success());
}

#[test]
fn disk_lists_presets_and_matches_every_search_term() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let system = dir.join("system");
    fs::create_dir(&system).unwrap();
    fs::write(system.join("fixture.clap"), []).unwrap();
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        cli(dir)
            .env("FF_TEST_CLAP_SYSTEM_ROOT", &system)
            .args(["-p", "song.ffp"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    let list = ["plugin", "preset", "list", "t1"];
    let quiet = listed("Quiet", "plugin#quiet", "Fixture Pack");
    assert_eq!(
        read(&run(&list)),
        reply(
            &[listed("Loud", "plugin#loud", "Built-in"), quiet.clone()],
            true,
            true
        )
    );
    for find in ["quiet", "QUIET dynamics PACK"] {
        assert_eq!(
            read(&run(&[&list[..], &["--find", find]].concat())),
            reply(std::slice::from_ref(&quiet), true, true)
        );
    }
    assert_eq!(
        read(&run(&[&list[..], &["--find", "quiet missing"]].concat())),
        reply(&[], true, true)
    );
    read(&run(&["track", "add", "Native"]));
    let error = run(&["plugin", "preset", "list", "t3"]);
    assert!(!error.status.success());
    let error: Value = serde_json::from_slice(&error.stderr).unwrap();
    assert_eq!(error["error"]["code"], "not_plugin_track");

    fs::rename(
        system.join("fixture.clap"),
        system.join("fixture-params.clap"),
    )
    .unwrap();
    assert_eq!(read(&run(&list)), reply(&[], false, true));
}

#[test]
fn disk_loads_presets_by_ref_and_name_and_saves_their_sound() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let system = dir.join("system");
    fs::create_dir(&system).unwrap();
    fs::write(system.join("fixture-live.clap"), []).unwrap();
    let presets = system.join("presets");
    fs::create_dir(&presets).unwrap();
    let first = presets.join("one#file.ffpreset");
    let second = presets.join("two.ffpreset");
    fs::write(&first, "Soft\nff.fixture\n0.5").unwrap();
    fs::write(&second, "Soft\nff.fixture\n0.75").unwrap();
    fs::write(presets.join("broken.ffpreset"), "Broken\nff.fixture\nbad").unwrap();
    fs::write(presets.join("gui.ffpreset"), "GUI\nff.fixture.gui\n0.5").unwrap();
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        cli(dir)
            .env("FF_TEST_CLAP_SYSTEM_ROOT", &system)
            .args(["-p", "song.ffp"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    let load = |preset| run(&["plugin", "preset", "load", "t1", preset]);
    let error = |output: Output, code| {
        assert!(!output.status.success());
        let result: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(result["error"]["code"], code);
        result["error"]["message"].as_str().unwrap().to_owned()
    };
    let ambiguity = error(load("sOfT"), "preset_not_unique");
    assert!(ambiguity.contains(first.to_str().unwrap()));
    assert!(ambiguity.contains(second.to_str().unwrap()));
    error(load("missing"), "unknown_preset");
    assert_eq!(
        error(load("Broken"), "preset_load_failed"),
        "invalid fixture preset level"
    );

    let measure = || {
        read(&run(&["measure", "--track", "t1", "--tail", "0"]))["peak_dbfs"]
            .as_f64()
            .unwrap()
    };
    let before = measure();
    let list = read(&run(&["plugin", "preset", "list", "t1"]));
    let preset = list["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|preset| preset["ref"] == first.to_str().unwrap())
        .unwrap();
    let reference = preset["ref"].as_str().unwrap();
    assert_eq!(
        read(&load(reference)),
        json!({"target": "t1", "track": "t1", "plugin": "ff.fixture",
        "preset": {"name": "Soft", "ref": reference, "category": preset["category"],
            "collection": preset["collection"]}})
    );
    let half = measure();
    assert!((before - half - 6.0206).abs() < 0.01);
    fs::remove_file(&first).unwrap();
    assert_eq!(measure(), half);
    assert_eq!(read(&load("qUiEt"))["preset"]["ref"], "plugin#quiet");
    assert!((before - measure() - 12.0412).abs() < 0.01);
    assert!(read(&run(&["render", "quiet.wav", "--tail", "0"]))["peak_dbfs"].is_number());
    assert!(dir.join("quiet.wav").exists());

    read(&run(&["track", "plugin", "t1", "ff.fixture.gui"]));
    error(load("GUI"), "presets_unsupported");
    error(load("missing"), "presets_unsupported");
    read(&run(&["track", "plugin", "t1", "ff.fixture"]));
    fs::rename(
        system.join("fixture-live.clap"),
        system.join("fixture-params.clap"),
    )
    .unwrap();
    error(load("quiet"), "presets_unsupported");
}

#[test]
fn insert_presets_list_and_extend_the_rendered_echo_tail() {
    if !plugin::in_fixture("insert_presets_list_and_extend_the_rendered_echo_tail") {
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
    let disk = |args: &[&str]| {
        cli(dir)
            .args(["-p", "song.ffp"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    read(&disk(&[
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect",
    ]));
    let list = read(&disk(&["plugin", "preset", "list", "i1"]));
    assert_eq!(list["target"], "i1");
    assert_eq!(list["track"], "t1");
    assert_eq!(list["plugin"], "ff.effect");
    let names: Vec<_> = list["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|preset| &preset["name"])
        .collect();
    assert_eq!(names, ["Long", "Short"]);
    let load = |name| disk(&["plugin", "preset", "load", "i1", name]);
    let error = load("missing");
    assert!(!error.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&error.stderr).unwrap()["error"]["code"],
        "unknown_preset"
    );

    // Isolate the energy after the song by subtracting the dry-length render's energy.
    let energy = |measurement: &Value| {
        10_f64.powf(measurement["rms_dbfs"].as_f64().unwrap() / 10.0)
            * measurement["duration_s"].as_f64().unwrap()
    };
    let measure = ["measure", "--track", "t1"];
    let tail = || {
        energy(&read(&disk(&measure)))
            - energy(&read(&disk(&["measure", "--track", "t1", "--tail", "0"])))
    };
    read(&load("short"));
    let short = tail();
    let loaded = read(&load("long"));
    assert_eq!(loaded["target"], "i1");
    assert_eq!(loaded["track"], "t1");
    assert_eq!(loaded["preset"]["ref"], "plugin#long");
    assert!(tail() > short);
    read(&load("short"));
    let before = read(&disk(&measure));

    // Disk commands have no shared history. Verify undo through a live session.
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(Some(song), true, NoInput).unwrap();
    let live = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let run = |args: &[&str]| read(&cli(dir).args(args).arg("--json").output().unwrap());
    run(&["plugin", "preset", "load", "i1", "long"]);
    run(&["undo"]);
    assert_eq!(run(&measure), before);
    run(&["quit", "--force"]);
    live.join().unwrap();
}

#[test]
fn live_no_wait_queues_then_reports_the_complete_index() {
    if !plugin::in_fixture("live_no_wait_queues_then_reports_the_complete_index") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let server = Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(None, false, NoInput).unwrap();
    let live = thread::spawn(move || server.run(&session).expect("serve fixture session"));
    let run = |args: &[&str]| read(&cli(dir).args(args).arg("--json").output().unwrap());
    run(&["track", "add", "Keys"]);
    run(&["track", "plugin", "t1", "ff.fixture"]);
    let poll = ["plugin", "preset", "list", "t1", "--no-wait"];
    assert_eq!(run(&poll), reply(&[], true, false));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let result = run(&poll);
        if result["complete"] == true {
            assert_eq!(
                result,
                reply(
                    &[
                        listed("Loud", "plugin#loud", "Built-in"),
                        listed("Quiet", "plugin#quiet", "Fixture Pack")
                    ],
                    true,
                    true
                )
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "fixture preset index did not finish"
        );
        thread::sleep(Duration::from_millis(10));
    }
    run(&["quit", "--force"]);
    live.join().unwrap();
}
