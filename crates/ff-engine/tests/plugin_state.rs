//! Saved CLAP patches preserve binary state and reject invalid data.

use std::fs;

use ff_core::{Project, Ticks};
use ff_dsp::{AudioPool, Render};
use serde_json::{Value, json};

#[path = "support/plugin.rs"]
mod plugin;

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
