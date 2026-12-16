//! Device-free playback of hosted inserts and return effects.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/no_input.rs"]
mod no_input;
#[path = "support/plugin.rs"]
mod plugin;

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::Ordering::{Relaxed, Release},
    },
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Document, EditPhase, Project};
use ff_dsp::Render;
use ff_engine::{Request, Session, SessionHandle, live::TransportCommand};

const RATE: u32 = 48_000;
const ECHO: usize = 4_800;
const LOOKAHEAD: usize = 48; // Live master latency at 48 kHz, even with limiting off.

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("CLAP echo"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("patch new", &["gate"]),
        ("cable add", &["gate", "note.vel", "out.in"]),
        ("track add", &["keys", "--patch", "gate"]),
        ("note add", &["t1", "C4", "0", "0.01"]),
    ] {
        edit(&mut doc, name, args);
    }
    doc
}

fn add_effect(doc: &mut Document, id: &str) {
    edit(doc, "track insert add", &["t1", "clap", "--plugin", id]);
}

fn add_return_effect(doc: &mut Document, id: &str) {
    edit(doc, "return add", &[]);
    edit(doc, "send set", &["t1", "r1", "0"]);
    edit(doc, "return effect add", &["r1", "clap", "--plugin", id]);
}

fn open(file: &Path) -> SessionHandle {
    Session::start_with_input(Some(file.to_owned()), false, no_input::NoInput)
        .expect("fixture session")
}

fn shutdown_without_leaking_echoes(session: SessionHandle) {
    assert_ne!(ff_clap::FIXTURE_LIVE_ECHOES.load(Relaxed), 0);
    session.shutdown_and_wait();
    assert_eq!(
        ff_clap::FIXTURE_LIVE_ECHOES.load(Relaxed),
        0,
        "shutdown returned with a live echo instance"
    );
}

fn wait_for_dirty(session: &SessionHandle) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !session.status().dirty && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    session.status().dirty
}

#[test]
fn saving_an_editor_change_preserves_feedback_and_playback() {
    if !plugin::in_fixture("saving_an_editor_change_preserves_feedback_and_playback") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let session = open(&file);
    assert!(!session.status().dirty);
    ff_clap::fixture_edit_feedback(0.8);
    session.execute(Command::Play.into()).result.unwrap();
    assert!(
        wait_for_dirty(&session),
        "effect edit did not mark the session dirty"
    );
    session
        .execute(Command::Save { file: None }.into())
        .result
        .unwrap();
    assert!(!session.status().dirty);
    shutdown_without_leaking_echoes(session);

    let saved = Project::load(&file).unwrap();
    assert_eq!(feedback(&saved, "i1"), Some(0.8_f64.to_le_bytes()));
    let samples = compare_live_with_render(&saved);
    let first = samples[ECHO * 2..]
        .iter()
        .position(|sample| *sample > 0.05)
        .unwrap()
        + ECHO * 2;
    assert_eq!(
        samples[first + ECHO * 2].to_bits(),
        (samples[first] * 0.8).to_bits()
    );
}

fn remove(insert: &str) -> Command {
    Command::InsertRemove {
        track: "t1".into(),
        insert: insert.into(),
    }
}

fn feedback(project: &Project, id: &str) -> Option<[u8; 8]> {
    project
        .clap_target(id)?
        .state()
        .map(|bytes| bytes[..8].try_into().expect("fixture feedback"))
}

#[test]
fn removing_an_edited_insert_captures_its_state_for_undo() {
    if !plugin::in_fixture("removing_an_edited_insert_captures_its_state_for_undo") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let session = open(&file);
    ff_clap::fixture_edit_feedback(0.8);
    session.execute(Command::Play.into()).result.unwrap();
    assert!(wait_for_dirty(&session));

    session.execute(remove("i1").into()).result.unwrap();
    assert_eq!(session.snapshot().tracks()[0].inserts(), []);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(
        feedback(&session.snapshot(), "i1"),
        Some(0.8_f64.to_le_bytes())
    );
    // Snapshot the restored instance, not just the bytes in the undo record.
    session
        .execute(Command::Save { file: None }.into())
        .result
        .unwrap();
    assert_eq!(
        feedback(&Project::load(&file).unwrap(), "i1"),
        Some(0.8_f64.to_le_bytes())
    );
    session.execute(Command::Redo.into()).result.unwrap();
    assert_eq!(session.snapshot().tracks()[0].inserts(), []);
}

#[test]
fn undo_restores_two_captured_inserts_removed_in_one_batch() {
    if !plugin::in_fixture("undo_restores_two_captured_inserts_removed_in_one_batch") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    add_effect(&mut doc, "ff.effect");
    edit(&mut doc, "track add", &["Bass"]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let session = open(&file);
    ff_clap::fixture_edit_feedback(0.8);
    session.execute(Command::Play.into()).result.unwrap();
    assert!(wait_for_dirty(&session));
    session
        .execute(Request::Batch(vec![
            (1, Command::parse_text("track move", &["t1", "2"]).unwrap()),
            (
                2,
                Command::parse_text("track insert remove", &["t2", "i1"]).unwrap(),
            ),
            (
                3,
                Command::parse_text("track insert remove", &["t2", "i2"]).unwrap(),
            ),
        ]))
        .result
        .unwrap();
    assert_eq!(session.snapshot().tracks()[1].inserts(), []);
    session.execute(Command::Undo.into()).result.unwrap();
    let restored = session.snapshot();
    assert_eq!(restored.tracks()[0].inserts().len(), 2);
    // The fixture edits whichever instance processes the next block.
    let mut restored_feedback = [feedback(&restored, "i1"), feedback(&restored, "i2")];
    restored_feedback.sort_unstable();
    assert_eq!(
        restored_feedback,
        [Some(0.5_f64.to_le_bytes()), Some(0.8_f64.to_le_bytes())]
    );
}

// Stage fixture bytes at the document's edit hook.
fn revise_feedback(doc: &mut Document, tempo: f64, feedback: f64) {
    revise_feedback_with(doc, Command::TempoSet { bpm: tempo }, feedback);
}

fn revise_feedback_with(doc: &mut Document, command: Command, feedback: f64) {
    doc.execute_with(command, |phase| {
        if let EditPhase::Command(project, _) = phase {
            let bytes = [feedback.to_le_bytes(), 0.5_f64.to_le_bytes()].concat();
            assert!(project.revise_clap_target("i1", Arc::from(bytes)));
        }
        Ok(())
    })
    .expect("stage fixture revision");
}

fn live_feedback(handle: &ff_clap::StateHandle) -> [u8; 8] {
    let bytes = handle
        .snapshot()
        .expect("live CLAP state")
        .bytes
        .expect("echo state");
    bytes[..8].try_into().expect("fixture feedback")
}

#[test]
fn undo_and_redo_load_insert_revisions_into_the_same_instance() {
    if !plugin::in_fixture("undo_and_redo_load_insert_revisions_into_the_same_instance") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    revise_feedback(&mut doc, 121.0, 0.5);
    revise_feedback(&mut doc, 122.0, 0.8);
    assert_revisions_keep_the_instance(&mut doc);
}

#[test]
fn undo_and_redo_load_return_revisions_across_a_layout_change() {
    if !plugin::in_fixture("undo_and_redo_load_return_revisions_across_a_layout_change") {
        return;
    }
    let mut doc = song();
    add_return_effect(&mut doc, "ff.effect");
    revise_feedback(&mut doc, 121.0, 0.5);
    let bypass = Command::parse_text("return effect bypass", &["r1", "i1", "on"]).unwrap();
    revise_feedback_with(&mut doc, bypass, 0.8);
    assert_revisions_keep_the_instance(&mut doc);
}

fn assert_revisions_keep_the_instance(doc: &mut Document) {
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let handle = input
        .effect_state_handle("i1")
        .expect("effect is active")
        .clone();
    assert_eq!(live_feedback(&handle), 0.8_f64.to_le_bytes());

    doc.undo().expect("undo state revision");
    input.update(doc.project());
    live.process(&mut []);
    input.reclaim();
    assert!(handle.same_instance(input.effect_state_handle("i1").expect("effect is active")));
    assert_eq!(live_feedback(&handle), 0.5_f64.to_le_bytes());

    doc.redo().expect("redo state revision");
    input.update(doc.project());
    live.process(&mut []);
    input.reclaim();
    assert!(handle.same_instance(input.effect_state_handle("i1").expect("effect is active")));
    assert_eq!(live_feedback(&handle), 0.8_f64.to_le_bytes());
}

#[test]
fn a_rejected_insert_undo_load_is_reported_and_preserves_the_live_sound() {
    if !plugin::in_fixture("a_rejected_insert_undo_load_is_reported_and_preserves_the_live_sound") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    revise_feedback(&mut doc, 121.0, 0.5);
    revise_feedback(&mut doc, 122.0, 0.8);
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let handle = input.effect_state_handle("i1").unwrap().clone();
    input.transport(TransportCommand::Play);
    ff_clap::fixture_edit_feedback(0.7);
    live.process(&mut [0.0; 512 * 2]);
    assert_eq!(live_feedback(&handle), 0.7_f64.to_le_bytes());

    ff_clap::FIXTURE_FAIL_LOAD.store(1, Release);
    doc.undo().unwrap();
    input.update(doc.project());
    live.process(&mut []);
    input.reclaim();
    let error = input.plugin_error("i1").unwrap();
    assert_eq!(error.code(), "clap_state_load");
    assert!(error.message().starts_with("i1:"));
    assert!(handle.same_instance(input.effect_state_handle("i1").unwrap()));
    assert_eq!(live_feedback(&handle), 0.7_f64.to_le_bytes());
}

#[test]
fn an_insert_added_live_keeps_echoing_after_stop() {
    if !plugin::in_fixture("an_insert_added_live_keeps_echoing_after_stop") {
        return;
    }
    let mut doc = song();
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    add_effect(&mut doc, "ff.effect");
    input.update(doc.project());
    input.transport(TransportCommand::Play);
    live.process(&mut [0.0; 512 * 2]);
    input.transport(TransportCommand::Stop);
    let mut tail = vec![0.0; 3 * ECHO * 2];
    live.process(&mut tail);
    assert!(!input.status().playing);
    let first = tail.iter().position(|sample| *sample > 0.05).unwrap();
    assert!((ECHO * 2 - 1024..ECHO * 2).contains(&first));
    let sample = tail[first];
    for (echo, gain) in [(1, 0.5), (2, 0.25)] {
        assert_eq!(
            tail[first + echo * ECHO * 2].to_bits(),
            (sample * gain).to_bits()
        );
    }
}

#[test]
fn a_missing_or_incompatible_insert_is_dry_and_reported_under_its_id() {
    if !plugin::in_fixture("a_missing_or_incompatible_insert_is_dry_and_reported_under_its_id") {
        return;
    }
    let mut doc = song();
    let (mut dry, mut dry_input) = engine::new(doc.project(), RATE);
    add_effect(&mut doc, "ff.effect.missing");
    add_effect(&mut doc, "ff.effect.mono");
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    dry_input.transport(TransportCommand::Play);
    input.transport(TransportCommand::Play);
    let mut reference = [0.0; 1024];
    let mut actual = [0.0; 1024];
    dry.process(&mut reference);
    live.process(&mut actual);
    assert!(reference.iter().any(|sample| *sample > 0.1));
    assert_eq!(actual.map(f32::to_bits), reference.map(f32::to_bits));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let session = Session::start_with_input(Some(file.clone()), false, no_input::NoInput).unwrap();
    let status = serde_json::to_value(session.status()).unwrap();
    let play = session.execute(Command::Play.into()).result.unwrap();
    for (insert, descriptor) in [("i1", "ff.effect.missing"), ("i2", "ff.effect.mono")] {
        let error = status["plugin_errors"][insert]
            .as_str()
            .expect("insert failure in status");
        assert!(error.contains(descriptor));
        assert!(
            play["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|warning| warning == error)
        );
        let reply = session.execute(
            Command::parse_text("track insert remove", &["t1", insert])
                .unwrap()
                .into(),
        );
        reply.result.unwrap();
    }
    assert!(
        serde_json::to_value(session.status())
            .unwrap()
            .get("plugin_errors")
            .is_none()
    );

    let silent = Session::start_with_input(Some(file), true, no_input::NoInput).unwrap();
    assert!(
        serde_json::to_value(silent.status())
            .unwrap()
            .get("plugin_errors")
            .is_none()
    );
}

#[test]
fn uninterrupted_live_playback_matches_the_offline_render() {
    if !plugin::in_fixture("uninterrupted_live_playback_matches_the_offline_render") {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    // Saved feedback 0.5 and mix 1.0. The entire output comes from the delay line.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved["tracks"][0]["inserts"][0]["state"] = "AAAAAAAA4D8AAAAAAADwPw==".into();
    std::fs::write(&file, saved.to_string()).unwrap();
    let project = Project::load(&file).unwrap();
    let expected = compare_live_with_render(&project);
    assert!(
        expected[..ECHO * 2]
            .iter()
            .all(|sample| sample.to_bits() == 0)
    );
    assert!(expected[ECHO * 2..].iter().any(|sample| *sample > 0.1));
}

#[test]
fn live_return_state_survives_removal_undo_save_and_reopen() {
    if !plugin::in_fixture("live_return_state_survives_removal_undo_save_and_reopen") {
        return;
    }
    let mut doc = song();
    add_return_effect(&mut doc, "ff.effect");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let mut session = open(&file);
    assert!(!session.status().dirty);

    let effect = Command::parse_text("return effect remove", &["r1", "i1"]).unwrap();
    let ret = Command::parse_text("return remove", &["r1"]).unwrap();
    for (value, request) in [
        (0.8_f64, effect.into()),
        (0.7_f64, Request::Batch(vec![(1, ret)])),
    ] {
        ff_clap::fixture_edit_feedback(value);
        assert!(
            wait_for_dirty(&session),
            "editor change did not mark the session dirty"
        );
        session.execute(request).result.unwrap();
        assert!(session.snapshot().clap_target("i1").is_none());
        session.execute(Command::Undo.into()).result.unwrap();
        assert_eq!(
            feedback(&session.snapshot(), "i1"),
            Some(value.to_le_bytes())
        );
        session
            .execute(Command::Save { file: None }.into())
            .result
            .unwrap();
        assert!(!session.status().dirty);
        shutdown_without_leaking_echoes(session);
        session = open(&file);
        assert_eq!(
            feedback(&session.snapshot(), "i1"),
            Some(value.to_le_bytes())
        );
    }
    ff_clap::fixture_edit_feedback(0.6);
    assert!(wait_for_dirty(&session));
    session
        .execute(Command::Save { file: None }.into())
        .result
        .unwrap();
    assert!(!session.status().dirty);
    shutdown_without_leaking_echoes(session);
    let reopened = open(&file);
    assert_eq!(
        feedback(&reopened.snapshot(), "i1"),
        Some(0.6_f64.to_le_bytes())
    );
}

#[test]
fn missing_return_effect_is_dry_and_reported_under_its_id() {
    if !plugin::in_fixture("missing_return_effect_is_dry_and_reported_under_its_id") {
        return;
    }
    let mut doc = song();
    add_return_effect(&mut doc, "ff.effect.missing");
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let session = open(&file);
    let status = serde_json::to_value(session.status()).unwrap();
    assert!(
        status["plugin_errors"]["i1"]
            .as_str()
            .unwrap()
            .contains("ff.effect.missing")
    );

    edit(&mut doc, "return effect remove", &["r1", "i1"]);
    let (mut dry, mut dry_input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    dry_input.transport(TransportCommand::Play);
    let mut actual = [0.0; 1024];
    let mut expected = [0.0; 1024];
    live.process(&mut actual);
    dry.process(&mut expected);
    assert!(expected.iter().any(|sample| *sample > 0.1));
    assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
}

#[test]
fn uninterrupted_live_return_matches_the_offline_render() {
    if !plugin::in_fixture("uninterrupted_live_return_matches_the_offline_render") {
        return;
    }
    let mut doc = song();
    add_return_effect(&mut doc, "ff.effect");
    compare_live_with_render(doc.project());
}

#[test]
fn return_echo_survives_stop_seek_and_chain_edits() {
    if !plugin::in_fixture("return_echo_survives_stop_seek_and_chain_edits") {
        return;
    }
    let mut doc = song();
    add_return_effect(&mut doc, "ff.effect");
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let handle = input.effect_state_handle("i1").unwrap().clone();
    input.transport(TransportCommand::Play);
    let mut first = [0.0; 512 * 2];
    live.process(&mut first);
    input.transport(TransportCommand::Stop);
    input.transport(TransportCommand::Seek("2".parse().unwrap()));
    let mut callback = [0.0; 62];
    let mut elapsed = first.len() / 2;
    for (name, args) in [
        ("return effect add", &["r1", "delay"][..]),
        ("return effect move", &["r1", "delay1", "1"]),
        ("return effect bypass", &["r1", "delay1", "on"]),
        ("return effect bypass", &["r1", "i1", "on"]),
        ("return effect move", &["r1", "i1", "1"]),
        ("return effect remove", &["r1", "delay1"]),
        ("return volume", &["r1", "-1"]),
        ("return pan", &["r1", "0.2"]),
        ("return mute", &["r1", "on"]),
        ("send set", &["t1", "r1", "-1"]),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        live.process(&mut callback);
        elapsed += callback.len() / 2;
        input.reclaim();
        assert!(
            handle.same_instance(input.effect_state_handle("i1").unwrap()),
            "{name}"
        );
    }
    // Let the first echo pass while bypassed. The second should still be on time.
    let mut bypassed = vec![0.0; ECHO * 2];
    live.process(&mut bypassed);
    elapsed += bypassed.len() / 2;
    assert!(bypassed.iter().all(|sample| sample.abs() < f32::EPSILON));
    edit(&mut doc, "return mute", &["r1", "off"]);
    edit(&mut doc, "return effect bypass", &["r1", "i1", "off"]);
    input.update(doc.project());
    let mut tail = vec![0.0; ECHO * 2];
    live.process(&mut tail);
    let at = 2 * (2 * ECHO + ff_clap::BLOCK_FRAMES + LOOKAHEAD - elapsed);
    assert!(tail[..at].iter().all(|sample| sample.abs() < f32::EPSILON));
    assert!(tail[at..at + 256].iter().any(|sample| *sample > 0.03));
    assert!(!input.status().playing);

    edit(&mut doc, "return remove", &["r1"]);
    input.update(doc.project());
    live.process(&mut callback);
    assert!(handle.snapshot().is_ok());
    input.reclaim();
    assert!(input.effect_state_handle("i1").is_none());
    assert!(handle.snapshot().is_err());
}

#[test]
fn live_master_chain_matches_the_render_and_edits_without_allocating() {
    let mut doc = song();
    for (name, args) in [
        ("master effect add", &["eq"][..]),
        ("master effect set", &["eq1.high_gain", "12"]),
        ("master effect add", &["compressor"]),
        ("master effect add", &["drive"]),
    ] {
        edit(&mut doc, name, args);
    }
    compare_live_with_render(doc.project());

    let (mut live, mut input) = engine::new(doc.project(), RATE);
    input.transport(TransportCommand::Play);
    let mut callback = [0.0; 64 * 2];
    live.process(&mut callback);
    for (name, args) in [
        ("master effect set", &["eq1.high_gain", "-6"][..]),
        ("master effect bypass", &["compressor1", "on"]),
        ("master effect move", &["drive1", "1"]),
        ("master effect remove", &["eq1"]),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        let count = allocation_counter::measure(|| live.process(&mut callback));
        assert_eq!(count.count_total, 0, "allocation after {name}");
        input.reclaim();
    }
}

#[test]
fn live_master_clap_matches_the_render_and_processes_the_whole_mix() {
    if !plugin::in_fixture("live_master_clap_matches_the_render_and_processes_the_whole_mix") {
        return;
    }
    let mut doc = song();
    let dry = compare_live_with_render(doc.project());
    edit(
        &mut doc,
        "master effect add",
        &["clap", "--plugin", "ff.effect.latency"],
    );
    let wet = compare_live_with_render(doc.project());
    let delay = (ff_clap::BLOCK_FRAMES + 32) * 2;
    assert!(dry[0] > 0.0);
    assert!(wet[..delay].iter().all(|&sample| sample == 0.0));
    assert_eq!(wet[delay].to_bits(), (dry[0] * 0.5).to_bits());
}

fn compare_live_with_render(project: &Project) -> Vec<f32> {
    let (mut live, mut input) = engine::new(project, RATE);
    input.transport(TransportCommand::Play);
    let mut render = Render::new(project, Some(0.35))
        .prepare_plugins()
        .expect("prepare saved render");
    let mut expected = vec![0.0; render.max_frames() * 2];
    let frames = render.try_read(&mut expected).expect("read saved render");
    expected.truncate(frames * 2);
    let mut actual = vec![0.0; expected.len() + LOOKAHEAD * 2];
    for chunk in actual.chunks_mut(257 * 2) {
        live.process(chunk);
    }
    assert_eq!(
        actual[LOOKAHEAD * 2..]
            .iter()
            .zip(&expected)
            .position(|(live, offline)| live.to_bits() != offline.to_bits()),
        None
    );
    expected
}

#[test]
fn moving_and_bypassing_an_insert_preserves_the_running_echo_until_retirement() {
    if !plugin::in_fixture(
        "moving_and_bypassing_an_insert_preserves_the_running_echo_until_retirement",
    ) {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let handle = input.effect_state_handle("i1").unwrap().clone();
    input.transport(TransportCommand::Play);
    let mut first = [0.0; 512 * 2];
    live.process(&mut first);
    assert!(first.iter().any(|sample| *sample > 0.05));
    input.transport(TransportCommand::Stop);
    let mut callback = [0.0; 62];
    let mut elapsed = first.len() / 2;
    for (name, args) in [
        ("track insert bypass", &["t1", "i1", "on"][..]),
        ("track insert add", &["t1", "eq"]),
        ("track insert move", &["t1", "i2", "1"]),
        ("track add", &["other"]),
        ("track volume", &["t1", "-1"]),
        ("track patch", &["t1", "factory:init"]),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        live.process(&mut callback);
        elapsed += callback.len() / 2;
        input.reclaim();
        assert!(
            handle.same_instance(input.effect_state_handle("i1").unwrap()),
            "{name}"
        );
    }
    // The first echo passes while bypassed. The second should still be on time.
    let mut bypassed = vec![0.0; ECHO * 2];
    live.process(&mut bypassed);
    elapsed += bypassed.len() / 2;
    assert!(bypassed.iter().all(|sample| sample.abs() < f32::EPSILON));
    // Seek to an empty part of the song and wrap there while the old tail rings.
    edit(&mut doc, "loop set", &["2", "2.01"]);
    edit(&mut doc, "loop on", &[]);
    edit(&mut doc, "track insert bypass", &["t1", "i1", "off"]);
    input.update(doc.project());
    input.transport(TransportCommand::Seek("2".parse().unwrap()));
    input.transport(TransportCommand::Play);
    assert!(handle.same_instance(input.effect_state_handle("i1").unwrap()));
    let mut tail = vec![0.0; ECHO * 2];
    live.process(&mut tail);
    let at = 2 * (2 * ECHO + ff_clap::BLOCK_FRAMES + LOOKAHEAD - elapsed);
    assert!(tail[..at].iter().all(|sample| sample.abs() < f32::EPSILON));
    assert!(tail[at..at + 256].iter().any(|sample| *sample > 0.03));

    edit(&mut doc, "track insert remove", &["t1", "i1"]);
    input.update(doc.project());
    live.process(&mut callback);
    assert!(
        handle.snapshot().is_ok(),
        "the callback did not dispose the effect"
    );
    input.reclaim();
    assert!(input.effect_state_handle("i1").is_none());
    assert!(
        handle.snapshot().is_err(),
        "reclaim disposed the removed effect"
    );
    assert_eq!(
        ff_clap::FIXTURE_STOPS.load(Relaxed),
        1,
        "retirement stopped the running echo"
    );
}

#[test]
fn equal_saved_inserts_with_distinct_assignments_do_not_share_an_instance() {
    if !plugin::in_fixture("equal_saved_inserts_with_distinct_assignments_do_not_share_an_instance")
    {
        return;
    }
    let mut doc = song();
    add_effect(&mut doc, "ff.effect");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let same_bytes = Project::load(&file).unwrap();
    assert_eq!(
        same_bytes.tracks()[0].inserts(),
        doc.project().tracks()[0].inserts()
    );
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    let old = input.effect_state_handle("i1").unwrap().clone();
    input.update(&same_bytes);
    live.process(&mut []);
    input.reclaim();
    assert!(!old.same_instance(input.effect_state_handle("i1").unwrap()));
    assert!(old.snapshot().is_err());
}
