//! The session owns the document and publishes coherent snapshots.
#![forbid(unsafe_code)]

use std::{
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use allocation_counter::measure;
use ff_core::{Command, Document, Outcome, Patch, Project, Ticks};
use ff_engine::{
    ControllerStatus, Request, Session, SessionHandle, Status, audio::AudioOptions, execute_batch,
};
use serde_json::{Value, json};

fn silent_session() -> SessionHandle {
    Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("the silent clock starts")
}

fn request(name: &str, args: &[&str]) -> Request {
    Command::parse_text(name, args)
        .expect("test command is valid")
        .into()
}

#[test]
fn listen_history_survives_wav_consumption_and_stop_but_not_open() {
    use ff_engine::input::{InputBackend, InputDevice, InputFailure, OpenedInput};
    struct NoInput;
    impl InputBackend for NoInput {
        fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
            Ok(vec![])
        }
        fn open(&mut self, _: &str) -> Result<OpenedInput, InputFailure> {
            Err(InputFailure::NotFound)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let session = Session::start_with_input(None, false, NoInput).unwrap();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    let song = dir.path().join("song.ffp");
    run("save", &[song.to_str().unwrap()]);
    let wav = dir.path().join("capture.wav");
    let wav = wav.to_str().unwrap();
    let listen = || {
        session
            .execute(request("listen", &["--last", "30", "--out", wav]))
            .result
    };
    assert_eq!(listen().unwrap_err().code, "listen_no_history");
    let until = |beat| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if session.status().transport.position >= beat {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "transport did not reach beat {beat}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    run("play", &[]);
    until(2.0);
    run("master volume", &["-6"]);
    let revision = session.status().revision;
    until(4.0);
    run("stop", &[]);
    let first = listen().unwrap();
    assert_eq!(first["source"], "history");
    assert_eq!(first["capture"], "master_post_ab_trim_pre_click");
    assert_eq!(first["partial"], true);
    assert_eq!(first["transport"]["playing"], false);
    assert_eq!(first["measured"]["limiter_reduction_db"], Value::Null);
    assert!(first["measured"].get("limiter_reduction_db").is_some());
    assert!(first.get("range").is_none());
    assert!((2.0..2.25).contains(&first["captured_s"].as_f64().unwrap()));
    assert!((0.0..1.0).contains(&first["ended_ago_s"].as_f64().unwrap()));
    assert_eq!(first["segments"][0]["cause"], "play");
    assert_eq!(first["segments"][1]["cause"], "edit");
    assert_eq!(first["segments"][1]["revision"], revision);
    let pcm = std::fs::read(wav).unwrap();
    std::fs::remove_file(wav).unwrap();
    let second = listen().unwrap();
    assert_eq!(first["segments"], second["segments"]);
    assert_eq!(pcm, std::fs::read(wav).unwrap());
    std::fs::remove_file(wav).unwrap();
    run("open", &[song.to_str().unwrap(), "--discard"]);
    assert_eq!(listen().unwrap_err().code, "listen_no_history");
    assert!(!Path::new(wav).exists());
}

fn patch_usage(row: &Value) -> Value {
    json!({
        "id": row["id"], "name": row["name"], "factory": row["factory"],
        "reference": row["reference"], "tracks": row["tracks"], "kits": row["kits"],
    })
}

#[test]
fn test_sessions_and_older_status_replies_have_no_controller() {
    let session = silent_session();
    assert_eq!(session.status().controller, ControllerStatus::default());

    let mut reply = session.execute(Command::Status.into()).result.unwrap();
    assert!(
        reply
            .as_object_mut()
            .unwrap()
            .remove("controller")
            .is_some()
    );
    assert_eq!(
        reply.as_object_mut().unwrap().remove("ab"),
        Some(Value::Null)
    );
    let older: Status = serde_json::from_value(reply).unwrap();
    assert_eq!(older.controller, ControllerStatus::default());
    assert_eq!(older.ab, None);
}

#[test]
fn ab_keep_groups_batches_and_edits_without_replacing_a() {
    let session = silent_session();
    let other = session.clone();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("track add", &["lead"]);
    let a = session.snapshot();
    assert_eq!(run("status", &[])["ab"], Value::Null);
    run("ab start", &["More space"]);
    assert_eq!(
        run("status", &[])["ab"],
        json!({"title":"More space","side":"b","loudness_match":false,"match_gain_db":null})
    );
    assert_eq!(session.status().undo_depth, 0);
    other
        .execute(Request::Batch(vec![
            (
                1,
                Command::parse_text("track volume", &["t1", "-6"]).unwrap(),
            ),
            (2, Command::parse_text("track pan", &["t1", "0.5"]).unwrap()),
        ]))
        .result
        .unwrap();
    let b = session.snapshot();
    run("play", &[]);
    run("ab switch", &[]);
    assert_eq!(other.snapshot(), a);
    assert_eq!(
        run("ab status", &[]),
        json!({"active":true,"title":"More space","side":"a","loudness_match":false,"match_gain_db":null})
    );
    assert!(session.status().transport.playing);
    run("ab switch", &["b"]);
    assert_eq!(other.snapshot(), b);
    run("ab switch", &["a"]);
    other
        .execute(request("track add", &["bass"]))
        .result
        .unwrap();
    let refined = session.snapshot();
    assert_eq!(refined.tracks()[0], b.tracks()[0]);
    assert_eq!(run("ab status", &[])["side"], "b");
    run("ab start", &["More space and bass"]);
    run("ab switch", &["a"]);
    assert_eq!(session.snapshot(), a);
    run("ab start", &[]);
    assert_eq!(session.snapshot(), refined);
    assert_eq!(run("ab status", &[])["title"], "More space and bass");
    run("undo", &[]);
    run("undo", &[]);
    assert_eq!(session.snapshot(), a);
    assert_eq!(
        session
            .execute(Command::Undo.into())
            .result
            .unwrap_err()
            .code,
        "nothing_to_undo"
    );
    run("redo", &[]);
    run("redo", &[]);
    run("ab switch", &["a"]);
    run("ab keep", &[]);
    assert_eq!(session.snapshot(), refined);
    assert_eq!(
        run("ab status", &[]),
        json!({"active":false,"title":null,"side":null,"loudness_match":false,"match_gain_db":null})
    );
    assert_eq!(session.status().undo_depth, 2);
    run("undo", &[]);
    assert_eq!(session.snapshot(), a);
    run("undo", &[]);
    assert_eq!(session.snapshot().tracks(), []);
    assert!(session.status().transport.playing);
}

fn wait_for_trim(session: &SessionHandle, expected: f64, tolerance: f64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let gain = session.status().ab.and_then(|ab| ab.match_gain_db);
        if gain.is_some_and(|db| (db - expected).abs() <= tolerance) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "expected {expected} dB, got {gain:?}"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn ab_match_tracks_b_edits_without_changing_offline_measurements() {
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("track add", &["lead"]);
    run("note add", &["t1", "C4", "0", "4"]);
    run("track volume", &["t1", "-24"]);
    let wait_gain = |expected| wait_for_trim(&session, expected, 0.0);
    run("ab start", &["Louder"]);
    run("track volume", &["t1", "0"]);
    let before = run("measure", &[]);
    let matched = run("ab match", &[]);
    assert_eq!(matched["loudness_match"], true);
    assert_eq!(matched["match_gain_db"], 0.0);
    wait_gain(-12.0);
    assert_eq!(run("measure", &[]), before);
    run("loop set", &["6", "8"]);
    run("loop on", &[]);
    wait_gain(0.0);
    run("loop set", &["6", "6.5"]);
    wait_gain(-12.0);
    run("loop off", &[]);
    assert_eq!(run("ab switch", &[])["match_gain_db"], 0.0);
    assert_eq!(run("ab switch", &[])["match_gain_db"], -12.0);
    run("track volume", &["t1", "-18"]);
    wait_for_trim(&session, -6.0, 0.1);
    let gain = run("status", &[])["ab"]["match_gain_db"].as_f64().unwrap();
    assert!((gain + 6.0).abs() < 0.1, "expected -6 dB, got {gain}");
    run("track volume", &["t1", "-48"]);
    wait_gain(12.0);
    run("track mute", &["t1", "on"]);
    wait_gain(0.0);
    run("track mute", &["t1", "off"]);
    wait_gain(12.0);
    let disabled = run("ab match", &["off"]);
    assert_eq!(disabled["loudness_match"], false);
    assert_eq!(disabled["match_gain_db"], Value::Null);
    assert_eq!(run("ab match", &["on"])["match_gain_db"], 12.0);
    assert_eq!(run("ab keep", &[])["match_gain_db"], Value::Null);
    assert_eq!(run("status", &[])["ab"], Value::Null);
    run("ab start", &["Discard"]);
    assert_eq!(run("ab status", &[])["loudness_match"], false);
    run("track volume", &["t1", "0"]);
    run("ab match", &["on"]);
    wait_gain(-12.0);
    assert_eq!(run("ab discard", &[])["match_gain_db"], Value::Null);
    assert_eq!(run("status", &[])["ab"], Value::Null);
}

#[test]
fn ab_match_uses_no_trim_for_a_song_under_400_ms() {
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("track add", &["lead"]);
    run("clip add", &["t1", "0", "0.5"]);
    run("note add", &["t1", "C4", "0", "0.25"]);
    // First get a nonzero trim so we cannot mistake the initial 0 for a result.
    run("loop set", &["0", "2"]);
    run("loop on", &[]);
    run("ab start", &["Short song"]);
    run("track volume", &["t1", "-24"]);
    run("ab match", &["on"]);
    wait_for_trim(&session, 12.0, 0.0);
    run("loop off", &[]);
    wait_for_trim(&session, 0.0, 0.0);
}

#[test]
fn recording_from_a_lands_in_b_and_auditioning_a_finishes_the_take() {
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("track add", &["lead"]);
    run("ab start", &["Take"]);
    run("ab switch", &["a"]);
    run("record", &[]);
    assert_eq!(run("ab status", &[])["side"], "b");
    let mut midi = session.midi_router().unwrap();
    midi.handle(&[0x90, 60, 100]);
    let initial = session.status().transport.position;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if session.status().transport.position > initial + 0.02 {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        session.status().transport.position > initial + 0.02,
        "recording playhead did not advance"
    );
    run("ab switch", &["a"]);
    assert!(session.status().transport.playing);
    assert!(!session.status().recording);
    let no_notes: [&ff_core::Note; 0] = [];
    assert_eq!(session.snapshot().tracks()[0].notes(), no_notes);
    run("ab switch", &["b"]);
    assert_eq!(session.snapshot().tracks()[0].notes()[0].pitch().midi(), 60);
    assert_eq!(session.status().undo_depth, 1);
}

#[test]
fn shadowed_patches_keep_their_graph_and_track_usage_through_save_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("growth.ffp");
    let original = include_bytes!("../../ff-core/tests/fixtures/pre-growth.ffp");
    std::fs::write(&path, original).unwrap();
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("open", &[path.to_str().unwrap()]);
    assert!(!session.status().dirty);
    assert_eq!(session.status().revision, 0);
    assert_eq!(std::fs::read(&path).unwrap(), original);

    for (reference, control) in [("pad", "sub-bass"), ("factory:pad", "factory:pad")] {
        let represented = run("patch show", &[reference]);
        let graph = session.snapshot().patch(control).unwrap().clone();
        assert_eq!(represented["blocks"], json!(graph.blocks()));
        let export = dir
            .path()
            .join(format!("{control}.ffpatch").replace(':', "-"));
        run("patch export", &[reference, export.to_str().unwrap()]);
        assert_eq!(Patch::load(&export).unwrap().blocks(), graph.blocks());
    }

    let measure = |track| {
        serde_json::from_value::<ff_dsp::Measurement>(run("measure", &["--track", track])).unwrap()
    };
    let local = measure("t1");
    run("track patch", &["t1", "sub-bass"]);
    assert_eq!(local, measure("t1"));
    run("undo", &[]);
    run("track patch", &["t2", "factory:pad"]);
    let factory = measure("t2");
    assert_ne!(factory, local);
    run("save", &[]);
    run("open", &[]);
    assert!(!session.status().dirty);
    assert_eq!(session.snapshot().tracks()[1].patch(), Some("factory:pad"));
    for (command, project_name) in [
        (None, "pad"),
        (Some("patch rename"), "former-pad"),
        (Some("undo"), "pad"),
    ] {
        if let Some(command) = command {
            let args: &[&str] = if command == "undo" {
                &[]
            } else {
                &["pad", "former-pad"]
            };
            run(command, args);
        }
        let list = run("patch list", &[]);
        let rows: Vec<_> = list["patches"]
            .as_array()
            .unwrap()
            .iter()
            .map(patch_usage)
            .collect();
        let factory_reference = if project_name == "pad" {
            "factory:pad"
        } else {
            "pad"
        };
        assert!(rows.contains(&json!({
            "id": "factory:pad", "name": "pad", "factory": true,
            "reference": factory_reference, "tracks": ["t2"], "kits": [],
        })));
        assert!(rows.contains(&json!({
            "id": project_name, "name": project_name, "factory": false,
            "reference": project_name, "tracks": ["t1"], "kits": [],
        })));
        assert_eq!(measure("t1"), local);
        assert_eq!(measure("t2"), factory);
    }
}

#[test]
fn shadowed_patch_usage_counts_note_tracks_in_track_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("growth.ffp");
    std::fs::write(
        &path,
        include_bytes!("../../ff-core/tests/fixtures/pre-growth.ffp"),
    )
    .unwrap();
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("open", &[path.to_str().unwrap()]);
    run("track patch", &["t2", "factory:pad"]);
    run("track add", &["Drums", "--audio"]);
    run("track add", &["Second local", "--patch", "pad"]);

    let list = run("patch list", &[]);
    let rows: Vec<_> = list["patches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["name"] == "init" || row["name"] == "pad")
        .map(patch_usage)
        .collect();
    assert_eq!(
        rows,
        [
            json!({"id": "factory:init", "name": "init", "factory": true,
                   "reference": "init", "tracks": [], "kits": []}),
            json!({"id": "factory:pad", "name": "pad", "factory": true,
                   "reference": "factory:pad", "tracks": ["t2"], "kits": []}),
            json!({"id": "pad", "name": "pad", "factory": false,
                   "reference": "pad", "tracks": ["t1", "t4"], "kits": []}),
        ]
    );
}

#[test]
fn guarded_note_copy_rejects_an_edit_prepared_before_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let file = path.to_str().unwrap();
    let session = silent_session();
    let run = |name, args: &[&str]| session.execute(request(name, args)).result.unwrap();
    run("track add", &[]);
    run("clip add", &["t1", "0", "4"]);
    run("note add", &["t1", "C4", "0", "0.25"]);
    run("save", &[file]);
    run("open", &[]);
    let (before, generation) = session.snapshot_with_generation();
    let mut status = session.status();
    run("open", &[]);
    let reloaded = session.status();
    // Reopening the same file resets capture continuity without editing the project.
    assert!(reloaded.input.generation > status.input.generation);
    status.input.generation = reloaded.input.generation;
    assert_eq!(reloaded, status);

    let copy = || request("note copy", &["n1", "--to", "1", "--clip", "c1"]);
    let reply = session.execute_in_generation(copy(), generation);
    assert_eq!(reply.result.unwrap_err().code, "project_changed");
    assert_eq!(session.snapshot(), before);
    assert_eq!(session.status(), status);

    let (_, current) = session.snapshot_with_generation();
    let reply = session.execute_in_generation(copy(), current);
    assert_eq!(reply.result.unwrap()["notes"], json!(["n2"]));
}

#[test]
fn one_document_orders_edits_undo_and_redo() {
    let session = silent_session();
    let other = session.clone();
    assert_eq!(
        session
            .execute(request("track add", &["lead"]))
            .result
            .unwrap(),
        json!({"track":"t1"})
    );
    let before = session.snapshot();
    assert_eq!(
        other
            .execute(request("note add", &["t1", "C4", "0", "1"]))
            .result
            .unwrap(),
        json!({"note":"n1"})
    );
    assert_eq!(before.tracks()[0].note_count(), 0);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(session.snapshot().tracks()[0].note_count(), 0);
    other.execute(Command::Redo.into()).result.unwrap();
    assert_eq!(session.snapshot().tracks()[0].notes()[0].id(), "n1");
    assert_eq!(session.status().revision, 4);
    assert_eq!(session.status().undo_depth, 2);
}

#[test]
fn automation_batch_does_not_copy_the_growing_lane_for_each_edit() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::parse_text("track add", &["lead"]).unwrap())
        .unwrap();
    let commands: Vec<_> = (0..10_000)
        .map(|beat| Command::AutomationSet {
            track: "t1".into(),
            target: "volume".into(),
            beat: Ticks::try_from(f64::from(beat)).unwrap(),
            value: -12.0,
            param: None,
        })
        .enumerate()
        .map(|(index, cmd)| (index + 1, cmd))
        .collect();
    let bytes = measure(|| {
        let outcome = execute_batch(&mut doc, commands, None).unwrap();
        assert!(matches!(outcome, Outcome::Batch { applied: 10_000 }));
    })
    .bytes_total;
    assert_eq!(
        doc.project().tracks()[0].automation()[0].points().len(),
        10_000
    );
    // Allow for vector growth and staging, but not a full lane copy at each step.
    assert!(bytes < 1_600_000, "batch allocated {bytes} bytes");
}

#[test]
fn dirty_guards_save_reopen_and_notify_only_after_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let file = path.to_str().unwrap();
    let session = silent_session();
    let (send, changes) = mpsc::channel();
    session.subscribe(move |status| {
        let _sent = send.send((status.revision, status.dirty));
    });
    assert!(
        session
            .execute(request("save", &[]))
            .result
            .unwrap_err()
            .message
            .contains("path")
    );
    assert!(changes.try_recv().is_err());
    session
        .execute(request("track add", &["lead"]))
        .result
        .unwrap();
    assert_eq!(changes.try_recv().unwrap(), (1, true));
    assert!(
        session
            .execute(request("open", &[file]))
            .result
            .unwrap_err()
            .message
            .contains("--discard")
    );
    assert!(
        session
            .execute(request("quit", &[]))
            .result
            .unwrap_err()
            .message
            .contains("--force")
    );
    assert!(changes.try_recv().is_err());
    session.execute(request("save", &[file])).result.unwrap();
    assert_eq!(changes.try_recv().unwrap(), (1, false));
    assert_eq!(
        session.status().project_path.as_deref(),
        Some(Path::new(file))
    );
    assert_eq!(Project::load(&path).unwrap().tracks()[0].name(), "lead");
    session
        .execute(request("track remove", &["t1"]))
        .result
        .unwrap();
    session
        .execute(request("open", &["--discard"]))
        .result
        .unwrap();
    assert_eq!(session.snapshot().tracks()[0].name(), "lead");
    assert_eq!(session.status().undo_depth, 0);
    session.execute(request("open", &[file])).result.unwrap();
    assert!(!session.status().dirty);
}

#[test]
fn quantize_cannot_edit_or_end_a_recording_take() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let session = silent_session();
    for edit in [
        request("track add", &["lead"]),
        request("note add", &["t1", "C4", "0.1", "1"]),
        request("save", &[path.to_str().unwrap()]),
        request("record", &[]),
    ] {
        session.execute(edit).result.unwrap();
    }
    let before = session.status();
    let project = session.snapshot();
    assert!(before.recording);
    assert!(!before.dirty);

    let quantize = || Command::parse_text("note quantize", &["n1", "--grid", "0.25"]).unwrap();
    let error = session.execute(quantize().into()).result.unwrap_err();
    assert_eq!(error.code, "recording_active");
    let error = session
        .execute(Request::Batch(vec![
            (1, Command::TrackRemove { track: "t1".into() }),
            (2, quantize()),
        ]))
        .result
        .unwrap_err();
    assert_eq!(error.code, "recording_active");
    assert!(error.message.starts_with("line 2 (note quantize): "));

    let status = session.status();
    assert!(status.recording);
    assert!(!status.dirty);
    assert_eq!(status.revision, before.revision);
    assert_eq!(status.undo_depth, before.undo_depth);
    assert_eq!(session.snapshot(), project);
    session.execute(request("stop", &[])).result.unwrap();
    session.execute(quantize().into()).result.unwrap();
    assert!(session.status().dirty);
}

#[test]
fn batch_removal_checks_the_recording_track_at_its_new_position() {
    let session = silent_session();
    for args in [["Lead"], ["Bass"], ["Pad"]] {
        session.execute(request("track add", &args)).result.unwrap();
    }
    session.execute(Command::Record.into()).result.unwrap();
    for (removed, recording) in [("t1", true), ("t2", false)] {
        let move_track = Command::parse_text("track move", &["t1", "2"]).unwrap();
        let remove = Command::TrackRemove {
            track: removed.into(),
        };
        session
            .execute(Request::Batch(vec![(1, move_track), (2, remove)]))
            .result
            .unwrap();
        assert_eq!(session.status().recording, recording);
    }
    assert_eq!(session.snapshot().tracks()[0].name(), "Pad");
}

#[test]
fn history_retains_only_the_latest_five_hundred_steps() {
    let session = silent_session();
    for _ in 0..501 {
        session
            .execute(request("tempo set", &["120"]))
            .result
            .unwrap();
    }
    assert_eq!(session.status().undo_depth, 500);
    for _ in 0..500 {
        session.execute(Command::Undo.into()).result.unwrap();
    }
    assert_eq!(
        session
            .execute(Command::Undo.into())
            .result
            .unwrap_err()
            .code,
        "nothing_to_undo"
    );
    assert_eq!(session.status().redo_depth, 500);
}
