//! Live input lifecycle tests using a scripted backend, never an audio device.

use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use ff_core::{Command, Project};
use ff_engine::{
    Request, Session, SessionHandle,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat,
        InputSamples, InputState, OpenedInput,
    },
};
use serde_json::json;

const FIRST: &str = "fake:a";
const SECOND: &str = "fake:b";

#[derive(Default)]
struct Script {
    calls: Vec<String>,
    default: usize,
    failure: Option<InputFailure>,
    inventory_fails: bool,
    duplicate_id: bool,
    no_first_frame: bool,
    samples: Vec<InputSamples>,
    errors: Vec<InputErrors>,
}

#[derive(Clone, Default)]
struct Backend(Arc<Mutex<Script>>);

impl Backend {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.0
            .lock()
            .expect("the fake backend's script is not poisoned")
    }
}

struct Stream(Backend, String);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.script().calls.push(format!("drop {}", self.1));
    }
}

impl InputBackend for Backend {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        let mut script = self.script();
        script.calls.push("list".into());
        if script.inventory_fails {
            return Err(InputFailure::Inventory);
        }
        let mut devices: Vec<_> = [SECOND, FIRST]
            .into_iter()
            .map(|id| InputDevice {
                id: id.into(),
                name: "Microphone".into(),
            })
            .collect();
        if script.duplicate_id {
            devices.push(InputDevice {
                id: SECOND.into(),
                name: "Another microphone".into(),
            });
        }
        Ok(devices)
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        let mut script = self.script();
        let default = script.default;
        script.calls.push(format!("open {id} (default {default})"));
        let config = match id {
            FIRST => InputConfig {
                channels: 2,
                sample_rate_hz: 44_100,
                format: InputFormat::I16,
            },
            SECOND => InputConfig {
                channels: 2,
                sample_rate_hz: 48_000,
                format: InputFormat::F32,
            },
            "fake:u16" => InputConfig {
                channels: 2,
                sample_rate_hz: 48_000,
                format: InputFormat::U16,
            },
            _ => return Err(InputFailure::NotFound),
        };
        let failure = script.failure;
        if let Some(failure @ (InputFailure::PermissionDenied | InputFailure::UnsupportedFormat)) =
            failure
        {
            return Err(failure);
        }
        OpenedInput::start(config, |mut samples, errors| {
            script.calls.push(format!("play {id}"));
            if let Some(failure) = failure {
                return Err(failure);
            }
            if script.no_first_frame {
                samples.f32(&[]);
                samples.f32(&[0.0]);
            } else {
                match config.format {
                    InputFormat::F32 => samples.f32(&[0.0; 2]),
                    InputFormat::I16 => samples.i16(&[0; 2]),
                    InputFormat::U16 => samples.u16(&[32768; 2]),
                }
            }
            script.samples.push(samples);
            script.errors.push(errors);
            Ok(Stream(self.clone(), id.into()))
        })
    }
}

fn select(session: &SessionHandle, id: &str) -> ff_engine::Reply {
    session.execute(
        Command::InputSelect {
            device_id: id.into(),
        }
        .into(),
    )
}

#[test]
fn pins_exact_id_without_implicit_open_or_project_edit() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("song.ffp");
    let project = Project::new("A project");
    project.save(&file).unwrap();
    let backend = Backend::default();
    let session = Session::start_with_input(Some(file.clone()), false, backend.clone()).unwrap();
    let other = session.clone();
    assert_eq!(session.status().input.state, InputState::Off);
    other
        .execute(
            Command::parse_text("open", &[file.to_str().unwrap()])
                .unwrap()
                .into(),
        )
        .result
        .unwrap();
    let before = session.status();
    assert_eq!(before.input.state, InputState::Off);
    assert_eq!(
        other.execute(Command::InputStatus.into()).result.unwrap()["state"],
        "off"
    );
    assert_eq!(backend.script().calls, Vec::<String>::new());
    assert_eq!(
        other.execute(Command::InputList.into()).result.unwrap(),
        json!([
            {"id": FIRST, "name": "Microphone"}, {"id": SECOND, "name": "Microphone"}
        ])
    );
    assert_eq!(backend.0.lock().unwrap().calls, ["list"]);
    select(&session, SECOND).result.unwrap();
    backend.0.lock().unwrap().default = 1;
    select(&other, SECOND).result.unwrap();
    assert_eq!(
        backend.0.lock().unwrap().calls,
        ["list", "open fake:b (default 0)", "play fake:b"]
    );
    assert_eq!(other.status().input.selected.as_deref(), Some(SECOND));
    assert_eq!(other.status().input.config.unwrap().sample_rate_hz, 48_000);
    select(&session, FIRST).result.unwrap();
    assert_eq!(
        backend.0.lock().unwrap().calls[3..],
        ["drop fake:b", "open fake:a (default 1)", "play fake:a"]
    );
    other.execute(Command::InputOff.into()).result.unwrap();
    assert_eq!(
        backend.0.lock().unwrap().calls.last().unwrap(),
        "drop fake:a"
    );
    let mut off = other.status().input;
    assert!(off.generation > before.input.generation);
    off.generation = before.input.generation;
    assert_eq!(off, before.input);
    assert!(
        session
            .execute(Request::Batch(vec![(1, Command::InputOff)]))
            .result
            .is_err()
    );
    let after = session.status();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.undo_depth, before.undo_depth);
    assert_eq!(after.redo_depth, before.redo_depth);
    assert!(!after.dirty);
}

#[test]
fn publishes_latest_complete_channel_peaks_independent_of_transport() {
    let backend = Backend::default();
    let session = Session::start_with_input(None, false, backend.clone()).unwrap();
    let meters = session.execute(Command::Meters.into()).result.unwrap();
    let assert_peaks = |left, right| {
        let input = session.status().input;
        assert_eq!(input.state, InputState::Active);
        assert_eq!(input.peaks_dbfs, [left, right]);
    };
    select(&session, SECOND).result.unwrap();
    assert_peaks(None, None);
    {
        let mut script = backend.0.lock().unwrap();
        let allocations = allocation_counter::measure(|| {
            script.samples[0].f32(&[0.25, 1.0]);
            script.samples[0].f32(&[0.25, 0.0, -0.5, -0.25, 0.0, 0.125]);
            script.errors[0].report(InputFailure::Xrun);
        });
        assert_eq!(allocations.count_total, 0);
    }
    assert_peaks(Some(20.0 * 0.5_f32.log10()), Some(20.0 * 0.25_f32.log10()));
    backend.0.lock().unwrap().samples[0].f32(&[0.0, 0.0]);
    assert_peaks(None, None);
    select(&session, FIRST).result.unwrap();
    assert_eq!(
        session.status().input.config.unwrap().sample_rate_hz,
        44_100
    );
    backend.0.lock().unwrap().samples[1].i16(&[i16::MIN, 0, 0, 16384]);
    assert_peaks(Some(0.0), Some(20.0 * 0.5_f32.log10()));
    select(&session, "fake:u16").result.unwrap();
    backend.0.lock().unwrap().samples[2].u16(&[32768, 0]);
    assert_peaks(None, Some(0.0));
    assert!(!session.status().transport.playing);
    assert_eq!(
        session.execute(Command::Meters.into()).result.unwrap(),
        meters
    );
    assert_eq!(session.status().revision, 0);
}

#[test]
fn reports_failures_without_fallback_and_ignores_old_callbacks() {
    let backend = Backend::default();
    let session = Session::start_with_input(None, false, backend.clone()).unwrap();
    assert_eq!(
        select(&session, "fake:gone").result.unwrap_err().code,
        "input_not_found"
    );
    assert_eq!(
        session.status().input.selected.as_deref(),
        Some("fake:gone")
    );
    assert_eq!(session.status().input.state, InputState::Error);
    for (failure, code) in [
        (InputFailure::PermissionDenied, "input_permission_denied"),
        (InputFailure::Play, "input_play"),
        (InputFailure::UnsupportedFormat, "input_unsupported_format"),
    ] {
        backend.0.lock().unwrap().failure = Some(failure);
        assert_eq!(select(&session, SECOND).result.unwrap_err().code, code);
        let input = session.status().input;
        assert_eq!(input.state, InputState::Error);
        assert_eq!(input.reason, Some(failure));
        assert_eq!(input.selected.as_deref(), Some(SECOND));
        assert_eq!(input.peaks_dbfs, Vec::<Option<f32>>::new());
    }
    assert!(
        !backend
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| call.contains(FIRST))
    );
    backend.0.lock().unwrap().failure = None;
    select(&session, SECOND).result.unwrap();
    let (send, recv) = mpsc::channel();
    session.subscribe(move |status| {
        let _sent = send.send(status.input.clone());
    });
    assert!(!session.status().transport.playing);
    {
        let script = backend.0.lock().unwrap();
        script.errors[0].report(InputFailure::DeviceChanged);
    }
    let input = recv.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(input.state, InputState::Lost);
    assert_eq!(input.reason, Some(InputFailure::DeviceChanged));
    assert_eq!(input.peaks_dbfs, [None, None]);
    let call_count = backend.0.lock().unwrap().calls.len();
    assert_eq!(
        backend.0.lock().unwrap().calls.last().unwrap(),
        "drop fake:b"
    );
    assert_eq!(session.status().input, input);
    assert_eq!(backend.0.lock().unwrap().calls.len(), call_count);
    select(&session, SECOND).result.unwrap();
    {
        let mut script = backend.0.lock().unwrap();
        script.samples[0].f32(&[1.0, 1.0]);
        script.errors[0].report(InputFailure::Disconnected);
    }
    assert_eq!(session.status().input.state, InputState::Active);
    assert_eq!(session.status().input.peaks_dbfs, [None, None]);
    session.execute(Command::InputOff.into()).result.unwrap();
    backend.0.lock().unwrap().errors[1].report(InputFailure::Disconnected);
    assert_eq!(session.status().input.state, InputState::Off);
    backend.0.lock().unwrap().inventory_fails = true;
    assert_eq!(
        session
            .execute(Command::InputList.into())
            .result
            .unwrap_err()
            .code,
        "input_inventory"
    );
}

#[test]
fn list_omits_all_devices_that_share_an_id() {
    let backend = Backend::default();
    backend.script().duplicate_id = true;
    let session = Session::start_with_input(None, false, backend.clone()).unwrap();
    assert_eq!(
        session.execute(Command::InputList.into()).result.unwrap(),
        json!([{"id": FIRST, "name": "Microphone"}])
    );
    assert_eq!(backend.script().calls, ["list"]);
}

#[test]
fn play_without_a_complete_frame_times_out_and_drops_the_stream() {
    let backend = Backend::default();
    backend.script().no_first_frame = true;
    let session = Session::start_with_input(None, false, backend.clone()).unwrap();
    assert_eq!(
        select(&session, SECOND).result.unwrap_err().code,
        "input_start_timeout"
    );
    let input = session.status().input;
    assert_eq!(input.state, InputState::Error);
    assert_eq!(input.selected.as_deref(), Some(SECOND));
    assert!(input.config.is_none());
    assert_eq!(input.peaks_dbfs, Vec::<Option<f32>>::new());
    assert_eq!(
        backend.script().calls,
        ["open fake:b (default 0)", "play fake:b", "drop fake:b"]
    );
    {
        let mut script = backend.script();
        script.samples[0].f32(&[1.0, 1.0]);
        script.no_first_frame = false;
    }
    assert_eq!(session.status().input, input);
    select(&session, SECOND).result.unwrap();
    let input = session.status().input;
    assert_eq!(input.state, InputState::Active);
    assert_eq!(input.peaks_dbfs, [None, None]);
}

#[test]
fn no_audio_never_calls_the_input_backend() {
    let backend = Backend::default();
    let session = Session::start_with_input(None, true, backend.clone()).unwrap();
    assert_eq!(session.status().input.reason, Some(InputFailure::Disabled));
    assert_eq!(
        select(&session, SECOND).result.unwrap_err().code,
        "input_disabled"
    );
    let input = session.status().input;
    assert_eq!(input.selected.as_deref(), Some(SECOND));
    assert_eq!(input.state, InputState::Error);
    assert_eq!(input.reason, Some(InputFailure::Disabled));
    assert_eq!(
        session
            .execute(Command::InputList.into())
            .result
            .unwrap_err()
            .code,
        "input_disabled"
    );
    session.execute(Command::InputOff.into()).result.unwrap();
    assert_eq!(session.status().input.state, InputState::Off);
    assert_eq!(session.status().input.reason, Some(InputFailure::Disabled));
    assert_eq!(session.status().input.selected, None);
    assert_eq!(backend.script().calls, Vec::<String>::new());
}
