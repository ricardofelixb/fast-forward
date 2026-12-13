use std::sync::Arc;

use ff_core::{Command, Document, Project, init_patch};
use serde_json::{Value, json};

use super::{AudioPool, Change, LiveChange, instrument_changes, live_changes};
use crate::{Pcm, SAMPLE_RATE};

const SAMPLE: &str = "audio/kick.wav";

fn kit_track() -> Document {
    let mut data = serde_json::to_value(Project::new("kit edits")).expect("project serializes");
    data["kits"] = json!([{
        "name": "rack",
        "pads": [{"note": 36, "label": "Kick", "patch": "init", "pitch": 60}]
    }]);
    let mut doc = Document::new(serde_json::from_value(data).expect("valid project with a kit"));
    edit(&mut doc, "track add", &["drums", "--patch", "rack"]);
    doc
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn project(data: Value) -> Project {
    serde_json::from_value(data).expect("test project deserializes")
}

fn reloads(before: &Project, after: &Project, pools: (&AudioPool, &AudioPool)) -> bool {
    live_changes(before, after, SAMPLE_RATE, pools)
        .iter()
        .any(|change| matches!(change.0, Change::Patch(0, _)))
}

#[test]
fn live_oscillator_changes_rebuild_only_for_effective_unison_edits() {
    let mut doc = Document::new(Project::new("unison edits"));
    edit(&mut doc, "patch new", &["synth", "--from", "init"]);
    edit(&mut doc, "track add", &["keys", "--patch", "synth"]);
    let pool = AudioPool::default();
    for (setting, value, replaces_instrument) in [
        ("osc1.spread", "25", false),
        ("osc1.unison", "5", true),
        ("osc1.wave", "square", false),
        ("osc1.spread", "40", true),
        ("osc1.spread", "0", true),
        ("osc1.unison", "7", false),
    ] {
        let before = doc.project().clone();
        edit(&mut doc, "block set", &["synth", setting, value]);
        assert_eq!(
            reloads(&before, doc.project(), (&pool, &pool)),
            replaces_instrument,
            "{setting} {value}"
        );
    }
}

#[test]
fn volume_lane_edit_only_updates_the_lane_on_a_kit_track() {
    let mut doc = kit_track();
    let before = doc.project().clone();
    edit(&mut doc, "automation set", &["t1", "volume", "0", "-20"]);

    let pool = AudioPool::default();
    let changes = live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool));
    assert!(matches!(
        changes.as_slice(),
        [LiveChange(Change::Lane(0, Some(_)))]
    ));
}

#[test]
fn changing_the_kit_assignment_or_pad_mapping_reloads_the_track() {
    let mut data = serde_json::to_value(kit_track().project()).unwrap();
    let mut other = data["kits"][0].clone();
    other["name"] = json!("other-rack");
    data["kits"] = json!([data["kits"][0], other]);
    let before = project(data.clone());
    let pool = AudioPool::default();
    for assignment in ["other-rack", "init"] {
        let mut doc = Document::new(before.clone());
        edit(&mut doc, "track patch", &["t1", assignment]);
        assert!(
            reloads(&before, doc.project(), (&pool, &pool)),
            "{assignment}"
        );
    }
    let mut doc = Document::new(before.clone());
    edit(
        &mut doc,
        "kit pad set",
        &["rack", "36", "init", "--pitch", "61"],
    );
    assert!(reloads(&before, doc.project(), (&pool, &pool)));
}

#[test]
fn changing_a_pad_patch_origin_reloads_even_with_the_same_graph() {
    let doc = kit_track();
    let before = doc.project();
    let mut data = serde_json::to_value(before).unwrap();
    data["patches"] = json!([init_patch()]);
    let after = project(data);
    assert_eq!(before.patch("init").unwrap(), after.patch("init").unwrap());
    let pool = AudioPool::default();
    // These two fixtures differ only in pad resolution. Compare the instruments
    // directly so loading separate track identities cannot account for a rebuild.
    let mut changes = Vec::new();
    instrument_changes(
        (before, &before.tracks()[0]),
        (&after, &after.tracks()[0]),
        0,
        SAMPLE_RATE,
        (&pool, &pool),
        |change| changes.push(change),
    );
    assert!(matches!(changes.as_slice(), [Change::Patch(0, _)]));
}

#[test]
fn unresolved_kit_or_pad_targets_still_reload() {
    let data = serde_json::to_value(kit_track().project()).unwrap();
    let pool = AudioPool::default();
    // Project::load rejects these, but live_changes also accepts deserialized snapshots.
    let mut missing_kit = data.clone();
    missing_kit["tracks"][0]["patch"] = json!("missing");
    let mut missing_pad = data;
    missing_pad["kits"][0]["pads"][0]["patch"] = json!("missing");
    for snapshot in [project(missing_kit), project(missing_pad)] {
        assert!(reloads(&snapshot, &snapshot, (&pool, &pool)));
    }
}

fn sampler_kit_track() -> Document {
    let mut doc = kit_track();
    edit(&mut doc, "patch new", &["sampled-kick"]);
    edit(&mut doc, "block add", &["sampled-kick", "sampler"]);
    edit(
        &mut doc,
        "block set",
        &["sampled-kick", "sampler1.sample", SAMPLE],
    );
    let mut data = serde_json::to_value(doc.project()).expect("project serializes");
    data["kits"][0]["pads"][0]["patch"] = json!("sampled-kick");
    Document::new(project(data))
}

fn pcm(value: f32) -> Arc<Pcm> {
    Arc::new(Pcm {
        rate: SAMPLE_RATE,
        frames: Box::new([[value; 2]]),
    })
}

fn kick_pool() -> AudioPool {
    let mut pool = AudioPool::default();
    pool.insert(SAMPLE.into(), pcm(0.5));
    pool
}

#[test]
fn changing_the_resolved_pad_patch_reloads_the_kit() {
    let mut doc = sampler_kit_track();
    let before = doc.project().clone();
    let pool = kick_pool();
    edit(
        &mut doc,
        "block set",
        &["sampled-kick", "sampler1.key", "48"],
    );
    assert!(reloads(&before, doc.project(), (&pool, &pool)));
}

#[test]
fn changing_a_referenced_sample_reloads_the_kit() {
    let doc = sampler_kit_track();
    let project = doc.project();
    let before = kick_pool();
    let empty = AudioPool::default();
    let mut after = before.clone();
    after.insert(SAMPLE.into(), pcm(1.0));
    for pools in [(&before, &after), (&before, &empty), (&empty, &before)] {
        assert!(reloads(project, project, pools));
    }
}

#[test]
fn missing_sample_in_both_pools_does_not_reload_the_kit() {
    let doc = sampler_kit_track();
    let pool = AudioPool::default();
    assert!(!reloads(doc.project(), doc.project(), (&pool, &pool)));
}

#[test]
fn unrelated_sample_media_does_not_reload_a_kit() {
    let doc = sampler_kit_track();
    let before = kick_pool();
    let mut after = before.clone();
    after.insert("audio/unrelated.wav".into(), pcm(0.5));
    assert!(!reloads(doc.project(), doc.project(), (&before, &after)));
}
