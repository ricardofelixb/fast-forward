//! List CLAP presets on disk and poll the shared index in a live session.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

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

fn read(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI returns JSON")
}

fn listed(name: &str, reference: &str, collection: &str) -> Value {
    json!({"name": name, "ref": reference, "category": "Dynamics", "collection": collection,
        "location": "plugin", "features": ["Dynamics"], "factory": true, "user": false})
}

fn reply(presets: Vec<Value>, supported: bool, complete: bool) -> Value {
    json!({"track": "t1", "plugin": "ff.fixture", "supported": supported,
        "complete": complete, "skipped": 0, "presets": presets})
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
        read(run(&list)),
        reply(
            vec![listed("Loud", "plugin#loud", "Built-in"), quiet.clone()],
            true,
            true
        )
    );
    for find in ["quiet", "QUIET dynamics PACK"] {
        assert_eq!(
            read(run(&[&list[..], &["--find", find]].concat())),
            reply(vec![quiet.clone()], true, true)
        );
    }
    assert_eq!(
        read(run(&[&list[..], &["--find", "quiet missing"]].concat())),
        reply(vec![], true, true)
    );
    read(run(&["track", "add", "Native"]));
    let error = run(&["plugin", "preset", "list", "t3"]);
    assert!(!error.status.success());
    let error: Value = serde_json::from_slice(&error.stderr).unwrap();
    assert_eq!(error["error"]["code"], "not_plugin_track");

    fs::rename(
        system.join("fixture.clap"),
        system.join("fixture-params.clap"),
    )
    .unwrap();
    assert_eq!(read(run(&list)), reply(vec![], false, true));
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
    let run = |args: &[&str]| read(cli(dir).args(args).arg("--json").output().unwrap());
    run(&["track", "add", "Keys"]);
    run(&["track", "plugin", "t1", "ff.fixture"]);
    let poll = ["plugin", "preset", "list", "t1", "--no-wait"];
    assert_eq!(run(&poll), reply(vec![], true, false));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let result = run(&poll);
        if result["complete"] == true {
            assert_eq!(
                result,
                reply(
                    vec![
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
