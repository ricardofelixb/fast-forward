//! Saved CLAP patches preserve binary state and reject invalid data.

use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::Ordering::Release},
    thread,
    time::{Duration, Instant},
};

use ff_clap::{FIXTURE_FAIL_SAVE, FIXTURE_LATE_DIRTY, fixture_edit_gain};
use ff_core::{AbSide, Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, Render};
use ff_engine::{Request, RequestError, Session, SessionHandle, execute_edit};
use serde_json::{Value, json};

#[path = "support/plugin.rs"]
mod plugin;

struct NoInput;

impl ff_engine::input::InputBackend for NoInput {
    fn list(
        &mut self,
    ) -> Result<Vec<ff_engine::input::InputDevice>, ff_engine::input::InputFailure> {
        Ok(Vec::new())
    }

    fn open(
        &mut self,
        _: &str,
    ) -> Result<ff_engine::input::OpenedInput, ff_engine::input::InputFailure> {
        Err(ff_engine::input::InputFailure::NotFound)
    }
}

fn fixture_state(gain: u8) -> Vec<u8> {
    [&[0, 255, 128, gain][..], &1.0_f64.to_le_bytes()].concat()
}

#[test]
fn explicit_save_snapshots_even_without_dirty_notifications() {
    if !plugin::in_fixture("explicit_save_snapshots_even_without_dirty_notifications") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    fs::write(&file, include_bytes!("fixtures/plugin-track.ffp")).unwrap();
    let session = Session::start_with_input(Some(file.clone()), false, NoInput).unwrap();
    assert!(!session.status().dirty);
    session
        .execute(Command::Save { file: None }.into())
        .result
        .unwrap();
    let saved = Project::load(&file).unwrap();
    assert_eq!(
        saved.tracks()[0].clap_state().map(AsRef::as_ref),
        Some(fixture_state(128).as_slice())
    );
}

fn execute(session: &SessionHandle, cmd: Command) -> Result<Value, RequestError> {
    session.execute(cmd.into()).result
}

fn open(file: &Path) -> SessionHandle {
    Session::start_with_input(Some(file.to_owned()), false, NoInput).expect("fixture session")
}

fn wait_for_dirty(session: &SessionHandle) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !session.status().dirty && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert!(session.status().dirty, "plugin did not report the edit");
}

fn render_wav(session: &SessionHandle, file: &Path) -> Result<Value, RequestError> {
    execute(
        session,
        Command::Render {
            file: file.to_string_lossy().into_owned(),
            from: None,
            to: None,
            tail: Some(0.0),
            rate: "48000".into(),
            bits: "32f".into(),
        },
    )
}

fn samples(session: &SessionHandle, file: &Path) -> Vec<f32> {
    render_wav(session, file).expect("render fixture");
    hound::WavReader::open(file)
        .expect("render produced a WAV")
        .samples::<f32>()
        .collect::<Result<_, _>>()
        .expect("valid WAV samples")
}

fn peak(session: &SessionHandle) -> f64 {
    execute(
        session,
        Command::Measure {
            track: Some("t1".into()),
            pad: None,
            ret: None,
            from: None,
            to: None,
            tail: Some(0.0),
        },
    )
    .expect("measure fixture track")["peak_dbfs"]
        .as_f64()
        .expect("audible fixture")
}

fn replace_with_same_descriptor(session: &SessionHandle) {
    let replacement = [
        Command::TrackPatch {
            track: "t1".into(),
            patch: "init".into(),
        },
        Command::TrackPlugin {
            track: "t1".into(),
            plugin: "ff.fixture".into(),
        },
    ];
    let batch = replacement
        .into_iter()
        .enumerate()
        .map(|(index, command)| (index + 1, command))
        .collect();
    session
        .execute(Request::Batch(batch))
        .result
        .expect("replace fixture with a fresh instance");
}

#[test]
fn shutdown_cancels_ab_match_during_clap_pre_roll() {
    if !plugin::in_fixture("shutdown_cancels_ab_match_during_clap_pre_roll") {
        return;
    }
    let session = open(Path::new("tests/fixtures/plugin-track.ffp"));
    let run = |name, args: &[&str]| {
        execute(&session, Command::parse_text(name, args).unwrap()).unwrap();
    };
    // A short loop far into the song still renders from beat zero.
    run("tempo set", &["120"]);
    run("loop set", &["10000", "10002"]);
    run("loop on", &[]);
    run("ab start", &["Late loop"]);
    run("track volume", &["t1", "-3"]);
    run("ab match", &["on"]);
    let timeout = Duration::from_secs(3);
    let wait_for_instances = |expected| {
        let deadline = Instant::now() + timeout;
        while ff_clap::fixture_instances() != expected && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ff_clap::fixture_instances(), expected);
    };
    wait_for_instances((2, 0)); // live and offline
    run("ab match", &["off"]);
    wait_for_instances((2, 1)); // release A without starting B
    run("ab match", &["on"]);
    wait_for_instances((3, 1));
    let (done, wait) = std::sync::mpsc::channel();
    let shutdown = thread::spawn(move || {
        session.shutdown_and_wait();
        ff_clap::shutdown();
        done.send(ff_clap::fixture_instances()).unwrap();
    });
    assert_eq!(wait.recv_timeout(timeout).unwrap(), (3, 3));
    shutdown.join().unwrap();
}

#[test]
fn ab_restores_live_clap_and_routes_editor_edits_to_b() {
    if !plugin::in_fixture("ab_restores_live_clap_and_routes_editor_edits_to_b") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    fs::write(&file, include_bytes!("fixtures/plugin-track.ffp")).unwrap();
    let session = open(&file);
    let run = |command| execute(&session, command).unwrap();
    let switch = |side| run(Command::AbSwitch { side: Some(side) });
    let gain = |expected| {
        assert_eq!(
            session.snapshot().tracks()[0]
                .clap_state()
                .unwrap()
                .as_ref(),
            fixture_state(expected)
        );
        let command = Command::parse_text("plugin param get", &["t1", "Gain"])
            .expect("valid parameter query");
        assert_eq!(run(command)["param"]["value"], f64::from(expected));
    };
    run(Command::Play);
    fixture_edit_gain(1, 96, true);
    wait_for_dirty(&session);
    let a = peak(&session);
    run(Command::AbStart {
        title: Some("Softer synth".into()),
    });
    gain(96);
    fixture_edit_gain(1, 48, true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while session.status().undo_depth == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.status().undo_depth, 1);
    gain(48);
    let b = peak(&session);
    assert!((b - a - 20.0 * 0.5_f64.log10()).abs() < 1e-5);
    switch(AbSide::A);
    gain(96);
    assert!((peak(&session) - a).abs() < 1e-5);
    switch(AbSide::B);
    gain(48);
    assert!((peak(&session) - b).abs() < 1e-5);
    switch(AbSide::A);
    fixture_edit_gain(1, 24, true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while session.status().ab.unwrap().side != AbSide::B && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.status().ab.unwrap().side, AbSide::B);
    gain(24);
    assert!((peak(&session) - b - 20.0 * 0.5_f64.log10()).abs() < 1e-5);
    run(Command::Undo);
    gain(48);
    assert!((peak(&session) - b).abs() < 1e-5);
    run(Command::AbDiscard);
    gain(96);
    assert!((peak(&session) - a).abs() < 1e-5);
    assert!(session.status().transport.playing);
    assert!(session.status().dirty);

    run(Command::AbStart {
        title: Some("Keep a new gain".into()),
    });
    run(Command::parse_text("plugin param set", &["t1", "Gain", "32"]).unwrap());
    switch(AbSide::A);
    gain(96);
    run(Command::AbKeep);
    gain(32);
    assert_eq!(session.status().undo_depth, 1);
    run(Command::Undo);
    gain(96);
}

fn listen(dir: &Path, name: &str) -> (std::path::PathBuf, Command) {
    let wav = dir.join(name);
    let command = Command::parse_text(
        "listen",
        &[
            "--out",
            wav.to_str().expect("UTF-8 test path"),
            "--tail",
            "0",
        ],
    )
    .expect("valid listen command");
    (wav, command)
}

fn assert_matches_saved_listen(file: &Path, saved: &Project, live_wav: &Path, live: &Value) {
    let (saved_wav, command) = listen(
        file.parent().expect("test project directory"),
        "saved-listen.wav",
    );
    let disk =
        ff_engine::query::execute(saved, Some(file), 0, &command).expect("listen to saved state");
    assert_eq!(disk["measured"], live["measured"]);
    assert_eq!(
        fs::read(saved_wav).expect("saved WAV"),
        fs::read(live_wav).expect("live WAV")
    );
}

#[test]
fn playing_gain_edit_survives_export_history_and_reopen() {
    if !plugin::in_fixture("playing_gain_edit_survives_export_history_and_reopen") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).unwrap();
    song["tracks"][0]["pan"] = json!(-1);
    let t2 = &mut song["tracks"][1];
    t2["patch"] = json!({ "clap_id": "ff.fixture", "state": "AP+AIA==" });
    t2["muted"] = json!(false);
    let original = serde_json::to_vec(&song).unwrap();
    fs::write(&file, &original).unwrap();
    let session = open(&file);
    let baseline = samples(&session, &dir.path().join("baseline.wav"));
    let baseline_peak = peak(&session);
    let revision = session.status().revision;
    execute(&session, Command::Play).unwrap();
    fixture_edit_gain(1, 64, true);
    wait_for_dirty(&session);
    assert_eq!(session.status().revision, revision);
    assert_eq!(
        execute(&session, Command::Quit { force: false })
            .unwrap_err()
            .code,
        "unsaved_changes"
    );
    assert_eq!(
        execute(
            &session,
            Command::Open {
                file: Some(file.to_string_lossy().into_owned()),
                discard: false,
                buffer: None,
                no_audio: false,
                no_midi: true,
            }
        )
        .unwrap_err()
        .code,
        "unsaved_changes"
    );
    let edited = samples(&session, &dir.path().join("edited.wav"));
    assert_eq!(edited.len(), baseline.len());
    assert!(
        baseline
            .as_chunks::<2>()
            .0
            .iter()
            .any(|frame| frame[0] > 0.0 && frame[1] > 0.0)
    );
    assert!(
        edited
            .iter()
            .zip(baseline)
            .enumerate()
            .all(|(i, (&actual, initial))| {
                (actual - initial * if i % 2 == 0 { 0.5 } else { 1.0 }).abs() < f32::EPSILON
            })
    );
    assert!((peak(&session) - baseline_peak - 20.0 * 0.5_f64.log10()).abs() < 1e-5);
    assert_eq!(fs::read(&file).unwrap(), original);
    assert!(session.status().dirty);

    let (live_wav, command) = listen(dir.path(), "live-listen.wav");
    let live = execute(&session, command).unwrap();
    assert_eq!(live["project"]["dirty"], true);

    execute(
        &session,
        Command::TrackVolume {
            track: "t2".into(),
            db: -9.0,
        },
    )
    .unwrap();
    execute(&session, Command::Undo).unwrap();
    replace_with_same_descriptor(&session);
    assert!((peak(&session) - baseline_peak).abs() < 1e-5);
    execute(&session, Command::Undo).unwrap();
    assert_eq!(
        samples(&session, &dir.path().join("first-undo.wav")),
        edited
    );
    execute(&session, Command::Redo).unwrap();
    assert!((peak(&session) - baseline_peak).abs() < 1e-5);
    execute(&session, Command::Undo).unwrap();
    assert_eq!(samples(&session, &dir.path().join("undone.wav")), edited);
    execute(&session, Command::Save { file: None }).unwrap();
    assert!(!session.status().dirty);
    drop(session);
    let saved_bytes = fs::read(&file).unwrap();
    let headless = Session::start_with_input(Some(file.clone()), true, NoInput).unwrap();
    execute(&headless, Command::Save { file: None }).unwrap();
    assert_eq!(fs::read(&file).unwrap(), saved_bytes);
    drop(headless);
    let saved = Project::load(&file).unwrap();
    assert_matches_saved_listen(&file, &saved, &live_wav, &live);
    for (track, gain) in saved.tracks().iter().zip([64, 32]) {
        assert_eq!(track.clap_state().unwrap().as_ref(), fixture_state(gain));
    }
    let reopened = open(&file);
    assert_eq!(samples(&reopened, &dir.path().join("reopened.wav")), edited);
}

#[test]
fn capture_after_parameter_set_preserves_the_pre_set_undo_state() {
    if !plugin::in_fixture("capture_after_parameter_set_preserves_the_pre_set_undo_state") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    fs::write(&file, include_bytes!("fixtures/plugin-track.ffp")).unwrap();
    let mut doc = Document::new(Project::load(&file).unwrap());
    let before = Arc::clone(&doc.project().tracks()[0]);
    let original = Arc::from(fixture_state(64));
    doc.capture_clap_state(&before, &original);
    let mut canonical = Vec::new();
    doc.project().write_json(&mut canonical, None).unwrap();

    let set = Command::parse_text("plugin param set", &["t1", "Level", "0.25"]).unwrap();
    execute_edit(&mut doc, set, None).unwrap();
    let after = Arc::clone(&doc.project().tracks()[0]);
    let mut captured = fixture_state(32);
    captured[4..].copy_from_slice(&0.25_f64.to_le_bytes());
    let captured: Arc<[u8]> = captured.into();
    doc.capture_clap_state(&after, &captured);
    assert_eq!(doc.project().tracks()[0].clap_state(), Some(&captured));
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks()[0].clap_state(), Some(&original));

    doc.project().save(&file).unwrap();
    let reopened = Project::load(&file).unwrap();
    reopened.save(&file).unwrap();
    assert_eq!(fs::read(&file).unwrap(), canonical);
    doc.redo().unwrap();
    assert_eq!(doc.project().tracks()[0].clap_state(), Some(&captured));
}

#[test]
fn failed_save_keeps_file_and_late_notification_remains_dirty() {
    if !plugin::in_fixture("failed_save_keeps_file_and_late_notification_remains_dirty") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let original = include_bytes!("fixtures/plugin-track.ffp");
    fs::write(&file, original).unwrap();
    let session = open(&file);
    execute(&session, Command::Play).unwrap();
    fixture_edit_gain(1, 64, false);
    wait_for_dirty(&session);
    FIXTURE_FAIL_SAVE.store(1, Release);
    assert!(
        execute(&session, Command::Save { file: None })
            .unwrap_err()
            .message
            .contains("could not save CLAP state")
    );
    assert!(session.status().dirty);
    assert_eq!(fs::read(&file).unwrap(), original.as_slice());
    FIXTURE_FAIL_SAVE.store(0, Release);
    assert!(
        execute(
            &session,
            Command::Save {
                file: Some(dir.path().to_string_lossy().into_owned())
            }
        )
        .is_err()
    );
    assert!(session.status().dirty);
    assert_eq!(fs::read(&file).unwrap(), original.as_slice());
    FIXTURE_LATE_DIRTY.store(1, Release);
    execute(&session, Command::Save { file: None }).unwrap();
    assert!(session.status().dirty);
    assert_eq!(
        Project::load(&file).unwrap().tracks()[0]
            .clap_state()
            .unwrap()
            .as_ref(),
        fixture_state(64)
    );
    execute(&session, Command::Save { file: None }).unwrap();
    assert!(!session.status().dirty);
    assert_eq!(
        Project::load(&file).unwrap().tracks()[0]
            .clap_state()
            .unwrap()
            .as_ref(),
        fixture_state(63)
    );
}

#[test]
fn unavailable_plugin_state_survives_resave() {
    if !plugin::in_fixture("unavailable_plugin_state_survives_resave") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    for state in [Some("AP+A"), Some(""), None] {
        let mut song: Value =
            serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).unwrap();
        let patch = &mut song["tracks"][0]["patch"];
        *patch = json!({"clap_id": "uninstalled.instrument"});
        if let Some(state) = state {
            patch["state"] = json!(state);
        }
        fs::write(&file, serde_json::to_vec(&song).unwrap()).unwrap();
        let session = open(&file);
        let play = execute(&session, Command::Play).unwrap();
        assert!(
            play["warnings"][0]
                .as_str()
                .unwrap()
                .contains("uninstalled.instrument")
        );
        assert!(
            render_wav(&session, &dir.path().join("missing.wav"))
                .unwrap_err()
                .message
                .contains("uninstalled.instrument")
        );
        execute(
            &session,
            Command::TrackVolume {
                track: "t2".into(),
                db: -9.0,
            },
        )
        .unwrap();
        execute(&session, Command::Save { file: None }).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["tracks"][0]["patch"], song["tracks"][0]["patch"]);
    }
}

#[test]
fn invalid_state_is_rejected_even_without_the_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).unwrap();
    let limit = 16_usize * 1024 * 1024;
    // Padding puts this one byte over the decoded limit, without exceeding the encoded limit.
    let oversized = "A".repeat(4 * limit.div_ceil(3) - 1) + "=";
    for state in [json!("%%%"), Value::Null, json!(7), json!(oversized)] {
        song["tracks"][0]["patch"]["state"] = state;
        fs::write(&file, serde_json::to_vec(&song).unwrap()).unwrap();
        assert!(Project::load(&file).is_err());
    }
}

#[test]
fn offline_restore_uses_binary_state_and_rejects_unreadable_state() {
    if !plugin::in_fixture("offline_restore_uses_binary_state_and_rejects_unreadable_state") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut song: Value = serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).unwrap();
    let load = |song: &Value| {
        fs::write(&file, serde_json::to_vec(song).unwrap()).unwrap();
        Project::load(&file).unwrap()
    };
    let pool = AudioPool::default();
    let render = |project: &Project| {
        Render::with_audio(project, &pool, None, Ticks::ZERO, None, None, 48_000).unwrap()
    };
    let default = load(&song);
    song["tracks"][0]["patch"]["state"] = json!("AP+AQA==");
    let edited = load(&song);
    let mut baseline_samples = [0.0; 512];
    let mut edited_samples = [0.0; 512];
    render(&default)
        .prepare_plugins()
        .unwrap()
        .try_read(&mut baseline_samples)
        .unwrap();
    render(&edited)
        .prepare_plugins()
        .unwrap()
        .try_read(&mut edited_samples)
        .unwrap();
    assert!(baseline_samples.iter().any(|&sample| sample > 0.0));
    assert!(
        edited_samples
            .iter()
            .zip(baseline_samples)
            .all(|(&edited, baseline)| (edited - baseline * 0.5).abs() < f32::EPSILON)
    );
    song["tracks"][0]["patch"]["state"] = json!("AP+BQA==");
    let rejected = load(&song);
    assert!(
        matches!(render(&rejected).prepare_plugins(), Err(err) if err.to_string().contains("restore"))
    );
    let session = open(&file);
    let play = execute(&session, Command::Play).unwrap();
    assert!(play["warnings"][0].as_str().unwrap().contains("restore"));
    execute(&session, Command::Save { file: None }).unwrap();
    assert_eq!(Project::load(&file).unwrap(), rejected);
}
