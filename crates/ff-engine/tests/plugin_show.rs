//! Route editor commands through an isolated session and a simulated audio clock.
#![forbid(unsafe_code)]

use std::{
    fs, thread,
    time::{Duration, Instant},
};

use ff_clap::{
    fixture_instances,
    test_editor::{Call, Input, recording_window},
};
use ff_core::Command;
use ff_engine::{
    Request, Session, SessionHandle,
    input::{InputBackend, InputDevice, InputFailure, OpenedInput},
};
use serde_json::{Value, json};

#[path = "support/plugin.rs"]
mod plugin;

struct NoInput;

impl InputBackend for NoInput {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok(Vec::new())
    }
    fn open(&mut self, _: &str) -> Result<OpenedInput, InputFailure> {
        Err(InputFailure::NotFound)
    }
}

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("registered command")
}

fn show(session: &SessionHandle, target: &str) -> ff_engine::Reply {
    session.execute(command("plugin show", &[target]).into())
}

#[test]
fn show_opens_track_and_return_effects() {
    if !plugin::in_fixture("show_opens_track_and_return_effects") {
        return;
    }
    let live = Session::start_with_input(None, false, NoInput).unwrap();
    assert_eq!(
        show(&live, "x9").result.unwrap_err().code,
        "unknown_plugin_target"
    );
    for (name, args) in [
        ("track add", &["synth"][..]),
        (
            "track insert add",
            &["t1", "clap", "--plugin", "ff.effect.gui"][..],
        ),
        ("track insert add", &["t1", "eq"]),
        ("return add", &["echo"]),
        (
            "return effect add",
            &["r1", "clap", "--plugin", "ff.effect.gui"],
        ),
        ("return effect add", &["r1", "delay"]),
    ] {
        live.execute(command(name, args).into()).result.unwrap();
    }
    for id in ["i2", "delay1"] {
        assert_eq!(show(&live, id).result.unwrap_err().code, "not_clap_effect");
    }
    let (_window, calls) = recording_window(None);
    for id in ["i1", "i3"] {
        assert_eq!(
            show(&live, id).result.unwrap(),
            json!({"command":"plugin show","target":id})
        );
        assert_eq!(
            calls.recv_timeout(Duration::from_secs(2)).unwrap(),
            Call::Window
        );
        for call in [
            Call::Create,
            Call::SizeHints((320, 200), (320, 200), true),
            Call::Resize(320, 200),
            Call::Parent,
            Call::Map,
            Call::Show,
        ] {
            assert_eq!(calls.recv_timeout(Duration::from_secs(2)).unwrap(), call);
        }
    }
}

#[test]
fn focused_plugin_editor_toggles_transport() {
    if !plugin::in_fixture("focused_plugin_editor_toggles_transport") {
        return;
    }
    let live = Session::start_with_input(None, false, NoInput).unwrap();
    for (name, args) in [
        ("track add", &["synth"][..]),
        ("track plugin", &["t1", "ff.fixture.gui"]),
    ] {
        live.execute(command(name, args).into()).result.unwrap();
    }
    let (window, _calls) = recording_window(None);
    show(&live, "t1").result.unwrap();
    let revision = live.status().revision;
    assert!(!live.status().transport.playing);
    for playing in [true, false] {
        window.send(Input::ToggleTransport).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while live.status().transport.playing != playing {
            assert!(Instant::now() < deadline, "editor did not toggle playback");
            thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(live.status().revision, revision);
    live.shutdown_and_wait();
}

#[test]
fn show_accepts_the_old_wire_argument() {
    assert_eq!(
        Command::parse_wire(json!({"cmd":"plugin show", "args":{"track":"t1"}})).unwrap(),
        Command::parse_wire(json!({"cmd":"plugin show", "args":{"target":"t1"}})).unwrap()
    );
    assert!(Command::parse_text("plugin show", &["i.1"]).is_err());
}

#[test]
fn show_resolves_the_current_assignment_without_replacing_it() {
    if !plugin::in_fixture("show_resolves_the_current_assignment_without_replacing_it") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).unwrap();
    song["tracks"][0]["patch"]["clap_id"] = json!("ff.fixture.gui");
    fs::write(&file, serde_json::to_vec(&song).unwrap()).unwrap();

    let headless = Session::start_with_input(Some(file.clone()), true, NoInput).unwrap();
    assert_eq!(
        show(&headless, "t1").result.unwrap_err().code,
        "clap_editor_no_live_instance"
    );
    assert_eq!(fixture_instances(), (0, 0));
    let live = Session::start_with_input(Some(file.clone()), false, NoInput).unwrap();
    assert_eq!(
        show(&live, "t2").result.unwrap_err().code,
        "clap_unavailable"
    );
    assert_eq!(
        show(&live, "t1").result.unwrap_err().code,
        "clap_editor_display"
    );
    let (_window, calls) = recording_window(None);
    let observe = |calls_expected: &[Call]| {
        for call in calls_expected {
            assert_eq!(
                &calls
                    .recv_timeout(Duration::from_secs(2))
                    .expect("editor call"),
                call
            );
        }
    };
    let opened = [
        Call::Window,
        Call::Create,
        Call::SizeHints((320, 200), (320, 200), true),
        Call::Resize(320, 200),
        Call::Parent,
        Call::Map,
        Call::Show,
    ];
    let closed = [Call::Hide, Call::Destroy, Call::Release];
    let revision = live.status().revision;
    assert_eq!(
        show(&live, "t1").result.unwrap(),
        json!({"command":"plugin show","track":"t1"})
    );
    observe(&opened);
    show(&live, "t1").result.unwrap();
    observe(&[Call::Raise]);
    assert_eq!(fixture_instances(), (1, 0));
    assert_eq!(live.status().revision, revision);

    live.execute(Request::Batch(vec![
        (1, command("track patch", &["t1", "init"])),
        (2, command("track plugin", &["t1", "ff.fixture.gui"])),
    ]))
    .result
    .unwrap();
    observe(&closed);
    show(&live, "t1").result.unwrap();
    observe(&opened);
    assert_eq!(fixture_instances(), (2, 1));

    // Two separate edits queue instrument changes on opposite sides of a fence.
    live.execute(command("track patch", &["t1", "init"]).into())
        .result
        .unwrap();
    live.execute(command("track plugin", &["t1", "ff.fixture.gui"]).into())
        .result
        .unwrap();
    show(&live, "t1").result.unwrap();
    // The old window closes when its processor retires; the new one can open first.
    let transitions: Vec<_> = (0..closed.len() + opened.len())
        .map(|_| calls.recv_timeout(Duration::from_secs(2)).unwrap())
        .collect();
    assert!(
        transitions == [&closed[..], &opened[..]].concat()
            || transitions == [&opened[..], &closed[..]].concat(),
        "{transitions:?}"
    );

    live.execute(command("track remove", &["t1"]).into())
        .result
        .unwrap();
    observe(&closed);
    assert!(show(&live, "t1").result.is_err());

    live.execute(command("open", &[file.to_str().unwrap(), "--discard"]).into())
        .result
        .unwrap();
    show(&live, "t1").result.unwrap();
    observe(&opened);
    live.execute(command("quit", &[]).into()).result.unwrap();
    observe(&closed);
}
