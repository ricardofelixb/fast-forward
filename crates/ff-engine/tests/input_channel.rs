//! Resolve portable track assignments against the input active on this machine.

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

use ff_core::{Command, Document, Project};
use ff_engine::{
    Session, SessionHandle,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat, OpenedInput,
    },
};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Interface(Arc<Mutex<Vec<InputErrors>>>);

impl InputBackend for Interface {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok(["fake:mono", "fake:stereo"]
            .into_iter()
            .map(|id| InputDevice {
                id: id.into(),
                name: id.into(),
            })
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        let (channels, frame): (u16, &[f32]) = match id {
            "fake:mono" => (1, &[1.0]),
            "fake:stereo" => (2, &[-0.5, 0.25]),
            _ => return Err(InputFailure::NotFound),
        };
        OpenedInput::start(
            InputConfig {
                channels,
                sample_rate_hz: 48_000,
                format: InputFormat::F32,
            },
            |mut samples, errors| {
                samples.f32(frame);
                self.0
                    .lock()
                    .expect("fake interface is not poisoned")
                    .push(errors);
                Ok(())
            },
        )
    }
}

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("fixture command parses")
}

fn run(session: &SessionHandle, name: &str, args: &[&str]) -> Value {
    session
        .execute(command(name, args).into())
        .result
        .expect("fixture command succeeds")
}

fn saved_project(path: &Path) {
    let mut doc = Document::new(Project::new("portable"));
    for (name, args) in [
        ("track add", &["keys"][..]),
        ("track add", &["voice", "--audio"]),
        ("track add", &["spare"]),
        ("track input", &["t1", "1"]),
        ("track input", &["t2", "2"]),
    ] {
        doc.execute(command(name, args))
            .expect("fixture edit succeeds");
    }
    doc.project().save(path).expect("fixture project saves");
}

fn row(track: &str, channel: Option<u16>, state: &str, gain: Option<f32>) -> Value {
    json!({"track": track, "channel": channel, "state": state, "peak_dbfs": gain.map(|gain| 20.0 * gain.log10())})
}

fn routes(session: &SessionHandle) -> Value {
    let from_query = run(session, "input status", &[])["tracks"].clone();
    let from_status = serde_json::to_value(session.status().input).expect("input status is JSON");
    assert_eq!(from_query, from_status["tracks"]);
    from_query
}

#[test]
fn resolves_the_same_file_on_different_interfaces_without_mutating_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portable.ffp");
    saved_project(&file);
    let original = fs::read(&file).unwrap();
    let interface = Interface::default();
    let session = Session::start_with_input(Some(file.clone()), false, interface.clone()).unwrap();
    let first = row("t1", Some(1), "unavailable", None);
    let second = row("t2", Some(2), "unavailable", None);
    let off = row("t3", None, "off", None);
    assert_eq!(routes(&session), json!([first, second, off]));
    run(&session, "track input", &["t3", "2"]);
    assert!(interface.0.lock().unwrap().is_empty());
    run(&session, "undo", &[]);
    assert_eq!(routes(&session), json!([first, second, off]));

    run(&session, "input select", &["fake:mono"]);
    assert_eq!(
        routes(&session),
        json!([row("t1", Some(1), "active", Some(1.0)), second, off])
    );
    run(&session, "input select", &["fake:stereo"]);
    let stereo = json!([
        row("t1", Some(1), "active", Some(0.5)),
        row("t2", Some(2), "active", Some(0.25)),
        off,
    ]);
    let before = session.status();
    assert_eq!(routes(&session), stereo);
    let after = session.status();
    assert_eq!(
        (
            after.revision,
            after.dirty,
            after.undo_depth,
            after.redo_depth
        ),
        (
            before.revision,
            before.dirty,
            before.undo_depth,
            before.redo_depth
        )
    );
    interface.0.lock().unwrap()[1].report(InputFailure::Disconnected);
    assert_eq!(routes(&session), json!([first, second, off]));
    assert_eq!(session.status().input.state.to_string(), "lost");
    run(&session, "input select", &["fake:stereo"]);
    assert_eq!(routes(&session), stereo);
    run(&session, "input off", &[]);
    assert_eq!(routes(&session), json!([first, second, off]));
    run(&session, "save", &[]);
    assert_eq!(fs::read(&file).unwrap(), original);
}

#[test]
fn shares_channel_peaks_and_resolves_current_tracks_while_capturing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portable.ffp");
    saved_project(&file);
    let session = Session::start_with_input(None, false, Interface::default()).unwrap();
    run(&session, "input select", &["fake:stereo"]);
    assert_eq!(routes(&session), json!([]));
    run(&session, "open", &[file.to_str().unwrap()]);
    let first = row("t1", Some(1), "active", Some(0.5));
    let second = row("t2", Some(2), "active", Some(0.25));
    let off = row("t3", None, "off", None);
    assert_eq!(routes(&session), json!([first, second, off]));
    assert_eq!(session.status().armed.as_deref(), Some("t1"));
    run(&session, "track input", &["t3", "2"]);
    let shared = row("t3", Some(2), "active", Some(0.25));
    let assigned = json!([first, second, shared]);
    assert_eq!(routes(&session), assigned);
    run(&session, "track input", &["t2", "off"]);
    let second_off = row("t2", None, "off", None);
    assert_eq!(routes(&session), json!([first, second_off, shared]));
    run(&session, "undo", &[]);
    assert_eq!(routes(&session), assigned);
    run(&session, "redo", &[]);
    assert_eq!(routes(&session), json!([first, second_off, shared]));
    run(&session, "undo", &[]);
    for (name, args) in [
        ("track mute", &["t2", "on"][..]),
        ("track solo", &["t1", "on"]),
        ("track volume", &["t3", "-60"]),
        ("track pan", &["t3", "-1"]),
        ("play", &[]),
        ("seek", &["8"]),
        ("stop", &[]),
    ] {
        run(&session, name, args);
        assert_eq!(routes(&session), assigned, "after {name}");
    }
    run(&session, "track remove", &["t2"]);
    assert_eq!(routes(&session), json!([first, second]));
    run(&session, "undo", &[]);
    assert_eq!(routes(&session), assigned);
}
