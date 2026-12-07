//! Exercise input commands through the real CLI and IPC without capturing from hardware.
#![forbid(unsafe_code)]

#[path = "support/live.rs"]
mod live;

use std::{path::Path, process::Output, thread};

use ff_engine::{
    Session,
    input::{InputBackend, InputConfig, InputDevice, InputFailure, InputFormat, OpenedInput},
    ipc,
};
use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

const MIC: &str = "test:mic:b";

struct Input;

impl InputBackend for Input {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok([MIC, "test:mic:a"]
            .into_iter()
            .map(|id| InputDevice {
                id: id.into(),
                name: "Microphone".into(),
            })
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        if id != MIC {
            return Err(InputFailure::NotFound);
        }
        OpenedInput::start(
            InputConfig {
                channels: 2,
                sample_rate_hz: 48_000,
                format: InputFormat::F32,
            },
            |mut samples, _errors| {
                samples.f32(&[-0.5, 0.0]);
                Ok(())
            },
        )
    }
}

fn success(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = live::run(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn error(output: &Output, code: &str) -> Value {
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let data: Value = serde_json::from_slice(&output.stderr).expect("error reply is JSON");
    assert_eq!(data["error"]["code"], code);
    data
}

#[test]
fn lists_and_selects_exact_ids_and_prints_levels() {
    let temp = live::dirs();
    let root = temp.path();
    let server = ipc::Server::bind(&root.join("run/fast-forward/ff.sock")).unwrap();
    let session = Session::start_with_input(None, false, Input).unwrap();
    let server = thread::spawn(move || server.run(&session));

    assert_eq!(
        success(root, &["input", "list"]),
        b"test:mic:a  Microphone\ntest:mic:b  Microphone\n"
    );
    let devices: Value =
        serde_json::from_slice(&success(root, &["input", "list", "--json"])).unwrap();
    assert_eq!(
        devices,
        json!([
            {"id":"test:mic:a","name":"Microphone"}, {"id":MIC,"name":"Microphone"}
        ])
    );
    let test_active = |input: &Value| {
        assert_eq!(input["selected"], MIC);
        assert_eq!(input["state"], "active");
        assert_eq!(input["reason"], Value::Null);
        assert_eq!(
            input["config"],
            json!({"channels": 2, "sample_rate_hz": 48_000, "format": "f32"})
        );
        let peaks = input["peaks_dbfs"].as_array().expect("array of peaks");
        assert_eq!(peaks.len(), 2);
        assert!((peaks[0].as_f64().expect("channel 1 has signal") + 6.0206).abs() < 0.0001);
        assert_eq!(peaks[1], Value::Null);
    };
    let selected: Value =
        serde_json::from_slice(&success(root, &["input", "select", MIC, "--json"])).unwrap();
    test_active(&selected);
    let status: Value = serde_json::from_slice(&success(root, &["status", "--json"])).unwrap();
    test_active(&status["input"]);
    assert_eq!(status["audio"], Value::Null);
    assert_eq!(status["dirty"], false);
    assert_eq!(status["undo_depth"], 0);
    assert_cmd_snapshot!(
        "input_status",
        live::ff(root, "client", &["input", "status"]).env("XDG_RUNTIME_DIR", "../run")
    );
    let status = String::from_utf8(success(root, &["status"])).unwrap();
    assert!(status.contains("Audio: silent (disabled by --no-audio)."));
    assert!(status.contains("Input: active, test:mic:b, 2 channels, 48000 Hz, f32."));
    let text = String::from_utf8(success(root, &["input", "off"])).unwrap();
    assert!(text.starts_with("Input: off.\n  Capture: generation "));
    let off: Value = serde_json::from_slice(&success(root, &["input", "off", "--json"])).unwrap();
    assert!(off["generation"].as_u64().unwrap() > selected["generation"].as_u64().unwrap());
    assert_eq!(
        off,
        json!({"selected":null,"state":"off","reason":null,"config":null,"peaks_dbfs":[],"tracks":[],
               "generation":off["generation"],"dropped_frames":0,"xruns":0})
    );
    error(
        &live::run(root, &["input", "select", "Microphone", "--json"]),
        "input_not_found",
    );
    success(root, &["input", "select", MIC]);
    success(root, &["track", "add", "voice", "--audio"]);
    success(root, &["track", "add", "keys"]);
    success(root, &["track", "add", "spare"]);
    success(root, &["track", "input", "t1", "1"]);
    success(root, &["track", "input", "t2", "3"]);
    let status: Value =
        serde_json::from_slice(&success(root, &["input", "status", "--json"])).unwrap();
    assert_eq!(
        status["tracks"],
        json!([
            {"track":"t1", "channel":1, "state":"active", "peak_dbfs":status["peaks_dbfs"][0]},
            {"track":"t2", "channel":3, "state":"unavailable", "peak_dbfs":null},
            {"track":"t3", "channel":null, "state":"off", "peak_dbfs":null},
        ])
    );
    let text = String::from_utf8(success(root, &["input", "status"])).unwrap();
    assert!(text.ends_with(
        "  t1: channel 1, active, -6.0 dBFS\n  t2: channel 3, unavailable\n  t3: off\n"
    ));
    success(root, &["quit", "--force"]);
    server.join().unwrap().unwrap();
}

#[test]
fn input_is_live_only_and_no_audio_cannot_select() {
    let temp = live::dirs();
    let root = temp.path();
    let _live = live::Live::start(root);
    let data = error(
        &live::run(root, &["input", "select", MIC, "--json"]),
        "input_disabled",
    );
    assert_eq!(
        data["error"]["hint"],
        "Start fast-forward serve without --no-audio."
    );
    let status: Value =
        serde_json::from_slice(&success(root, &["input", "status", "--json"])).unwrap();
    assert_eq!(
        status,
        json!({"selected":MIC,"state":"error","reason":"disabled","config":null,"peaks_dbfs":[],"tracks":[],
               "generation":status["generation"],"dropped_frames":0,"xruns":0})
    );
    let text = String::from_utf8(success(root, &["input", "status"])).unwrap();
    assert!(text.starts_with("Input: error, test:mic:b. Audio input is disabled.\n"));
    let off: Value = serde_json::from_slice(&success(root, &["input", "off", "--json"])).unwrap();
    assert_eq!(
        off,
        json!({"selected":null,"state":"off","reason":"disabled","config":null,"peaks_dbfs":[],"tracks":[],
               "generation":off["generation"],"dropped_frames":0,"xruns":0})
    );
    for args in [&["list"][..], &["select", MIC], &["off"], &["status"]] {
        let command = [&["-p", "absent.ffp", "input"][..], args, &["--json"]].concat();
        let data = error(&live::run(root, &command), "input_live_only");
        assert_eq!(data["error"]["hint"], "Drop -p to use it live.");
    }
}

#[test]
fn registry_and_help_describe_live_non_editing_commands() {
    let temp = live::dirs();
    let root = temp.path();
    let catalog: Value = serde_json::from_slice(&success(root, &["commands", "--json"])).unwrap();
    for (verb, kind) in [
        ("list", "query"),
        ("select", "session"),
        ("off", "session"),
        ("status", "query"),
    ] {
        let spec = catalog["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == format!("input {verb}"))
            .unwrap();
        assert_eq!(spec["kind"], kind);
        assert_eq!(spec["needs_app"], true);
        assert_eq!(spec["undoable"], false);
        let help = String::from_utf8(success(root, &["input", verb, "--help"])).unwrap();
        assert!(help.contains(spec["example"].as_str().unwrap()));
        if verb == "select" {
            assert_eq!(spec["params"][0]["name"], "device_id");
        }
    }
}
