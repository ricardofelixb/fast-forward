//! Saved CLAP patches preserve binary state and reject invalid data.

use std::fs;

use ff_core::{Command, Project, Ticks};
use ff_dsp::{AudioPool, Render};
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

#[test]
fn explicit_save_snapshots_even_without_dirty_notifications() {
    if !plugin::in_fixture("explicit_save_snapshots_even_without_dirty_notifications") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    fs::write(&file, include_bytes!("fixtures/plugin-track.ffp")).unwrap();
    let session = ff_engine::Session::start_with_input(Some(file.clone()), false, NoInput).unwrap();
    assert!(!session.status().dirty);
    session
        .execute(Command::Save { file: None }.into())
        .result
        .unwrap();
    let saved = Project::load(&file).unwrap();
    assert_eq!(
        saved.tracks()[0].clap_state().map(AsRef::as_ref),
        Some(&[0, 255, 128, 128][..])
    );
}

#[test]
fn unavailable_plugin_state_survives_resave() {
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
        Project::load(&file).unwrap().save(&file).unwrap();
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
        .prepare_instruments()
        .unwrap()
        .try_read(&mut baseline_samples)
        .unwrap();
    render(&edited)
        .prepare_instruments()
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
        matches!(render(&rejected).prepare_instruments(), Err(err) if err.to_string().contains("restore"))
    );
}
