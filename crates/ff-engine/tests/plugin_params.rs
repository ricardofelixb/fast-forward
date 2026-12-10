//! Read live CLAP parameter revisions through the session.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use ff_clap::fixture_edit_gain;
use ff_core::Command;
use ff_engine::{Request, RequestError, Session, SessionHandle};
use serde_json::Value;

#[path = "support/no_input.rs"]
mod no_input;
#[path = "support/plugin.rs"]
mod plugin;

fn open(dir: &Path) -> SessionHandle {
    let file = dir.join("song.ffp");
    fs::write(&file, include_bytes!("fixtures/plugin-track.ffp")).expect("write fixture project");
    Session::start_with_input(Some(file), false, no_input::NoInput).expect("host fixture")
}

fn execute(session: &SessionHandle, args: &[&str]) -> Result<Value, RequestError> {
    let command = Command::parse_text(args[0], &args[1..]).expect("valid test command");
    session.execute(Request::Command(command)).result
}

fn value(session: &SessionHandle, param: &str) -> Value {
    execute(session, &["plugin param get", "t1", param]).expect("read live parameter")["param"]
        ["value"]
        .clone()
}

fn editor_gain(session: &SessionHandle, gain: u8) {
    fixture_edit_gain(1, gain, true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while value(session, "Gain") != f64::from(gain) {
        assert!(
            Instant::now() < deadline,
            "editor gain did not reach the instance"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn live_set_preserves_the_editor_gain_in_both_revisions() {
    if !plugin::in_fixture("live_set_preserves_the_editor_gain_in_both_revisions") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    editor_gain(&session, 64);
    let peak = || {
        execute(&session, &["measure", "--track", "t1", "--tail", "0"]).expect("measure fixture")
            ["peak_dbfs"]
            .as_f64()
            .expect("audible fixture")
    };
    let before = peak();

    execute(&session, &["plugin param set", "t1", "Level", "0.25"]).unwrap();
    assert_eq!(value(&session, "Gain"), 64.0);
    assert_eq!(value(&session, "Level"), 0.25);
    assert!((peak() - before - 20.0 * 0.25_f64.log10()).abs() < 0.001);
    assert!(session.status().dirty);
    execute(&session, &["save"]).unwrap();
    assert!(!session.status().dirty);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(value(&session, "Gain"), 64.0);
    assert_eq!(value(&session, "Level"), 1.0);
    assert!(session.status().dirty);
    execute(&session, &["redo"]).unwrap();
    assert_eq!(value(&session, "Gain"), 64.0);
    assert_eq!(value(&session, "Level"), 0.25);

    editor_gain(&session, 32);
    execute(&session, &["undo"]).unwrap();
    assert_eq!(value(&session, "Gain"), 64.0);
    execute(&session, &["redo"]).unwrap();
    assert_eq!(value(&session, "Level"), 0.25);
    assert_eq!(value(&session, "Gain"), 32.0);
}
