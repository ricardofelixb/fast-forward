//! Read live CLAP parameter revisions through the session.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    sync::atomic::Ordering::{Acquire, Release},
    thread,
    time::{Duration, Instant},
};

use ff_clap::{
    FIXTURE_FAIL_LOAD, FIXTURE_LIVE_FRAMES, FIXTURE_LIVE_LOADS, FIXTURE_STALL_PROCESS,
    fixture_edit_feedback, fixture_edit_gain, fixture_instances,
};
use ff_core::Command;
use ff_engine::{Request, RequestError, Session, SessionHandle};
use serde_json::{Value, json};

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
    let command = Command::parse_text(args[0], &args[1..])?;
    session.execute(Request::Command(command)).result
}

fn value(session: &SessionHandle, param: &str) -> Value {
    parameter(session, "t1", param)
}

fn parameter(session: &SessionHandle, target: &str, param: &str) -> Value {
    execute(session, &["plugin param get", target, param]).expect("read live parameter")["param"]
        ["value"]
        .clone()
}

fn render_peak(session: &SessionHandle, file: &Path) -> f32 {
    execute(
        session,
        &[
            "render",
            file.to_str().expect("UTF-8 fixture path"),
            "--bits",
            "32f",
            "--tail",
            "0",
        ],
    )
    .expect("render fixture");
    hound::WavReader::open(file)
        .expect("rendered WAV")
        .samples::<f32>()
        .map(|sample| sample.expect("valid sample").abs())
        .fold(0.0, f32::max)
}

fn wait_for(ready: impl Fn() -> bool, failure: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !ready() {
        assert!(Instant::now() < deadline, "{failure}");
        thread::sleep(Duration::from_millis(1));
    }
}

fn editor_gain(session: &SessionHandle, gain: u8) {
    fixture_edit_gain(1, gain, true);
    wait_for(
        || value(session, "Gain") == f64::from(gain),
        "editor gain did not reach the instance",
    );
}

#[test]
fn live_automation_discovers_and_creates_lanes_without_opening_another_instance() {
    if !plugin::in_fixture(
        "live_automation_discovers_and_creates_lanes_without_opening_another_instance",
    ) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    assert_eq!(fixture_instances(), (1, 0));
    let targets = execute(&session, &["automation targets", "t1"]).unwrap();
    let level = targets["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Level")
        .expect("Level target");
    assert_eq!(level["target"], "param:1");
    assert_eq!(level["automated"], false);
    let set = execute(
        &session,
        &["automation set", "t1", "param:Level", "0", "0.25"],
    )
    .unwrap();
    assert_eq!(set["lane"]["target"], "param:1");
    assert_eq!(set["lane"]["param"]["plugin"], "ff.fixture");
    assert_eq!(
        value(&session, "Level"),
        1.0,
        "storage does not send automation events yet"
    );
    assert_eq!(fixture_instances(), (1, 0));
}

#[test]
fn live_set_preserves_the_editor_gain_in_both_revisions() {
    if !plugin::in_fixture("live_set_preserves_the_editor_gain_in_both_revisions") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    editor_gain(&session, 64);
    let before = render_peak(&session, &dir.path().join("before.wav"));
    assert!(before > 0.0);

    execute(&session, &["plugin param set", "t1", "Level", "0.25"]).unwrap();
    assert_eq!(
        FIXTURE_LIVE_LOADS.load(Acquire),
        0,
        "stopped sets also use the audio block"
    );
    assert_eq!(value(&session, "Gain"), 64.0);
    assert_eq!(value(&session, "Level"), 0.25);
    assert!((render_peak(&session, &dir.path().join("after.wav")) - before * 0.25).abs() < 1e-6);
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

#[test]
fn live_preset_load_undo_restores_editor_gain_and_save_keeps_sound() {
    if !plugin::in_fixture("live_preset_load_undo_restores_editor_gain_and_save_keeps_sound") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    editor_gain(&session, 64);
    let before = render_peak(&session, &dir.path().join("before.wav"));
    assert!(before > 0.0);

    let (created, retired) = fixture_instances();
    let reply = execute(&session, &["plugin preset load", "t1", "quiet"]).unwrap();
    assert_eq!(reply["preset"]["ref"], "plugin#quiet");
    assert_eq!(value(&session, "Level"), 0.25);
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 1);
    assert_eq!(fixture_instances(), (created + 1, retired + 1));
    let quiet = render_peak(&session, &dir.path().join("quiet.wav"));
    assert!((quiet - before * 0.25).abs() < 1e-6);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(value(&session, "Level"), 1.0);
    assert_eq!(value(&session, "Gain"), 64.0);
    execute(&session, &["redo"]).unwrap();
    execute(&session, &["save"]).unwrap();
    drop(session);

    let reopened =
        Session::start_with_input(Some(dir.path().join("song.ffp")), false, no_input::NoInput)
            .unwrap();
    assert_eq!(value(&reopened, "Level"), 0.25);
    assert_eq!(
        render_peak(&reopened, &dir.path().join("reopened.wav")),
        quiet
    );
}

#[test]
fn live_return_preset_load_changes_the_echo_and_undo_restores_editor_feedback() {
    if !plugin::in_fixture(
        "live_return_preset_load_changes_the_echo_and_undo_restores_editor_feedback",
    ) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    execute(&session, &["clip remove", "c1"]).unwrap();
    execute(&session, &["return add"]).unwrap();
    execute(&session, &["send set", "t1", "r1", "0"]).unwrap();
    execute(
        &session,
        &["return effect add", "r1", "clap", "--plugin", "ff.effect"],
    )
    .unwrap();
    execute(&session, &["save"]).unwrap();
    execute(&session, &["play"]).unwrap();
    let mut midi = session.midi_router().unwrap();
    midi.handle(&[0x90, 60, 32]);
    let peak = || {
        session
            .meters()
            .strips
            .into_iter()
            .find(|strip| strip.id == "r1")
            .unwrap()
            .left
    };
    wait_for(|| peak() > 0.34, "return echo never built up");
    let before = peak();
    fixture_edit_feedback(0.4);
    wait_for(
        || parameter(&session, "i1", "Feedback") == 0.4,
        "editor edit did not reach the return",
    );

    let list =
        Command::parse_wire(json!({"cmd": "plugin preset list", "args": {"track": "i1"}})).unwrap();
    let list = session.execute(list.into()).result.unwrap();
    assert_eq!(list["target"], "i1");
    assert_eq!(list["return"], "r1");
    assert!(list.get("track").is_none());
    let load = Command::parse_wire(
        json!({"cmd": "plugin preset load", "args": {"track": "i1", "preset": "long"}}),
    )
    .unwrap();
    let reply = session.execute(load.into()).result.unwrap();
    assert_eq!(reply["target"], "i1");
    assert_eq!(reply["return"], "r1");
    assert!(reply.get("track").is_none());
    assert_eq!(parameter(&session, "i1", "Feedback"), 0.85);
    wait_for(
        || peak() > before * 1.5,
        "preset did not extend the playing echo",
    );
    assert!(session.status().dirty);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(parameter(&session, "i1", "Feedback"), 0.4);
    execute(&session, &["redo"]).unwrap();
    assert_eq!(parameter(&session, "i1", "Feedback"), 0.85);
    execute(&session, &["save"]).unwrap();
    assert!(!session.status().dirty);
    drop(session);
    let reopened =
        Session::start_with_input(Some(dir.path().join("song.ffp")), false, no_input::NoInput)
            .unwrap();
    assert_eq!(parameter(&reopened, "i1", "Feedback"), 0.85);
}

#[test]
fn live_set_changes_a_held_note_without_loading_state() {
    if !plugin::in_fixture("live_set_changes_a_held_note_without_loading_state") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    execute(&session, &["clip remove", "c1"]).unwrap();
    execute(&session, &["play"]).unwrap();
    let mut midi = session.midi_router().unwrap();
    midi.handle(&[0x90, 60, 127]);
    let peak = || session.meters().strips[0].left;
    wait_for(|| peak() > 0.0, "held note never sounded");
    let before = peak();

    let reply = execute(
        &session,
        &["plugin param set", "t1", "Level", "0.25", "--text"],
    )
    .unwrap();
    assert_eq!(reply["param"]["value"], 0.25);
    assert_eq!(reply["previous"]["value"], 1.0);
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 0);
    assert_eq!(fixture_instances(), (1, 0));
    wait_for(
        || (peak() - before * 0.25).abs() <= 1e-6,
        "held note did not get quieter",
    );
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Acquire), 0);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 1);
    assert_eq!(value(&session, "Level"), 1.0);
}

#[test]
fn playing_insert_set_changes_the_echo_without_loading_state() {
    if !plugin::in_fixture("playing_insert_set_changes_the_echo_without_loading_state") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    execute(&session, &["clip remove", "c1"]).unwrap();
    execute(
        &session,
        &["track insert add", "t1", "clap", "--plugin", "ff.effect"],
    )
    .unwrap();
    execute(&session, &["save"]).unwrap();
    execute(&session, &["play"]).unwrap();
    let mut midi = session.midi_router().unwrap();
    midi.handle(&[0x90, 60, 32]);
    let peak = || session.meters().strips[0].left;
    wait_for(
        || peak() > 0.0,
        "held note never sounded through the insert",
    );
    // Let the initial feedback reach its steady level before measuring the change.
    wait_for(|| peak() > 0.34, "initial echo never built up");
    let before = peak();
    let stops = ff_clap::FIXTURE_STOPS.load(Acquire);
    // The echo fixture consumes this flag on any state load, even headless preparation.
    FIXTURE_FAIL_LOAD.store(1, Release);
    let reply = execute(&session, &["plugin param set", "i1", "Feedback", "0.8"]).unwrap();
    assert_eq!(reply["previous"]["value"], 0.5);
    assert_eq!(reply["param"]["value"], 0.8);
    assert_eq!(FIXTURE_FAIL_LOAD.swap(0, Acquire), 1);
    wait_for(
        || peak() > before * 1.5,
        "feedback did not build up the playing echo",
    );
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Acquire), stops);
    assert!(session.status().dirty);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(parameter(&session, "i1", "Feedback"), 0.5);
    execute(&session, &["redo"]).unwrap();
    assert_eq!(parameter(&session, "i1", "Feedback"), 0.8);
    execute(&session, &["save"]).unwrap();
    drop(session);
    let reopened =
        Session::start_with_input(Some(dir.path().join("song.ffp")), false, no_input::NoInput)
            .unwrap();
    assert_eq!(parameter(&reopened, "i1", "Feedback"), 0.8);
}

#[test]
fn stopped_return_set_reaches_the_live_instance() {
    if !plugin::in_fixture("stopped_return_set_reaches_the_live_instance") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    execute(&session, &["return add"]).unwrap();
    execute(
        &session,
        &["return effect add", "r1", "clap", "--plugin", "ff.effect"],
    )
    .unwrap();
    FIXTURE_FAIL_LOAD.store(1, Release);
    let reply = execute(&session, &["plugin param set", "i1", "Mix", "0.25"]).unwrap();
    assert_eq!(reply["return"], "r1");
    assert_eq!(FIXTURE_FAIL_LOAD.swap(0, Acquire), 1);
    assert_eq!(parameter(&session, "i1", "Mix"), 0.25);
}

#[test]
fn stalled_audio_falls_back_and_a_failed_fallback_cannot_apply_later() {
    if !plugin::in_fixture("stalled_audio_falls_back_and_a_failed_fallback_cannot_apply_later") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    FIXTURE_STALL_PROCESS.store(1, Release);
    wait_for(
        || FIXTURE_STALL_PROCESS.load(Acquire) == 2,
        "audio did not pause",
    );
    let frames = FIXTURE_LIVE_FRAMES.load(Acquire);

    let start = Instant::now();
    execute(
        &session,
        &["plugin param set", "t1", "Level", "0.25", "--text"],
    )
    .unwrap();
    assert!(start.elapsed() >= Duration::from_millis(250));
    assert_eq!(
        FIXTURE_LIVE_FRAMES.load(Acquire),
        frames,
        "audio is still stalled"
    );
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 1);
    assert_eq!(fixture_instances(), (2, 1));
    assert_eq!(value(&session, "Level"), 0.25);
    execute(&session, &["undo"]).unwrap();

    // Reject the next headless instance's load before it can produce fallback bytes.
    let revision = session.status().revision;
    FIXTURE_FAIL_LOAD.store(3, Release);
    let error = execute(&session, &["plugin param set", "t1", "Level", "0.5"]).unwrap_err();
    assert_eq!(error.code, "clap_unavailable");
    assert_eq!(session.status().revision, revision);
    FIXTURE_STALL_PROCESS.store(0, Release);
    wait_for(
        || FIXTURE_LIVE_FRAMES.load(Acquire) >= frames + 2048,
        "audio did not resume",
    );
    assert_eq!(
        value(&session, "Level"),
        1.0,
        "neither stale value may apply after undo"
    );
}

#[test]
fn batch_loads_only_the_final_revision() {
    if !plugin::in_fixture("batch_loads_only_the_final_revision") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    let batch = vec![
        (
            1,
            Command::parse_text("plugin param set", &["t1", "Gain", "64"]).unwrap(),
        ),
        (
            2,
            Command::parse_text("track add", &["Spare", "--position", "1"]).unwrap(),
        ),
        (
            3,
            Command::parse_text("plugin param set", &["t2", "Level", "0.25"]).unwrap(),
        ),
    ];
    assert_eq!(fixture_instances(), (1, 0));
    session.execute(Request::Batch(batch)).result.unwrap();
    assert_eq!(session.status().undo_depth, 1);
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 1);
    assert_eq!(
        fixture_instances(),
        (3, 2),
        "only the two inactive edit instances retired"
    );
    assert_eq!(parameter(&session, "t2", "Gain"), 64.0);
    assert_eq!(parameter(&session, "t2", "Level"), 0.25);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 2);
    assert_eq!(value(&session, "Gain"), 128.0);
    assert_eq!(value(&session, "Level"), 1.0);
}

#[test]
fn batch_assignment_starts_the_live_instance_with_the_set_value() {
    if !plugin::in_fixture("batch_assignment_starts_the_live_instance_with_the_set_value") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    let batch = vec![
        (
            1,
            Command::parse_text("track plugin", &["t1", "ff.fixture.gui"]).unwrap(),
        ),
        (
            2,
            Command::parse_text("plugin param set", &["t1", "Level", "0.25"]).unwrap(),
        ),
    ];
    session.execute(Request::Batch(batch)).result.unwrap();
    assert_eq!(value(&session, "Level"), 0.25);
    assert_eq!(session.status().undo_depth, 1);
    assert_eq!(FIXTURE_LIVE_LOADS.load(Acquire), 1);

    execute(&session, &["undo"]).unwrap();
    assert_eq!(value(&session, "Level"), 1.0);
    execute(&session, &["redo"]).unwrap();
    assert_eq!(value(&session, "Level"), 0.25);
}

#[test]
fn rejected_live_load_restores_the_sound_and_leaves_history_untouched() {
    if !plugin::in_fixture("rejected_live_load_restores_the_sound_and_leaves_history_untouched") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path());
    execute(&session, &["plugin param set", "t1", "Level", "0.5"]).unwrap();
    execute(&session, &["save"]).unwrap();
    execute(&session, &["play"]).unwrap();
    let before = session.status();
    let peak = render_peak(&session, &dir.path().join("before.wav"));
    assert!(peak > 0.0);

    FIXTURE_FAIL_LOAD.store(1, Release);
    let edit = Command::parse_text("plugin param set", &["t1", "Level", "0.25"]).unwrap();
    let error = session
        .execute(Request::Batch(vec![(1, edit)]))
        .result
        .unwrap_err();
    assert_eq!(error.code, "clap_state_load");
    assert_eq!(value(&session, "Level"), 0.5);
    assert_eq!(
        render_peak(&session, &dir.path().join("rejected.wav")).to_bits(),
        peak.to_bits()
    );
    assert_eq!(session.status().revision, before.revision);
    assert!(!session.status().dirty);

    FIXTURE_FAIL_LOAD.store(1, Release);
    assert_eq!(
        execute(&session, &["undo"]).unwrap_err().code,
        "clap_state_load"
    );
    let rejected = session.status();
    assert_eq!(rejected.undo_depth, before.undo_depth);
    assert_eq!(rejected.redo_depth, before.redo_depth);
    assert!(!rejected.dirty);
    assert_eq!(value(&session, "Level"), 0.5);
    execute(&session, &["undo"]).unwrap();
    assert_eq!(value(&session, "Level"), 1.0);
}
