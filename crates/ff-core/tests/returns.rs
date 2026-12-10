//! Tests for return strips and sends in project files and document edits.

use std::{fs, path::Path};

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};

fn write_project(path: &Path, project: &Value) {
    fs::write(
        path,
        serde_json::to_vec(project).expect("serialize test project"),
    )
    .expect("write test project");
}

fn project_data(path: &Path) -> Value {
    let mut doc = Document::new(Project::new("mix"));
    doc.execute(Command::parse_text("track add", &["lead"]).expect("parse track add"))
        .expect("add a track");
    doc.project().save(path).expect("save test project");
    project_data_from_disk(path)
}

#[test]
fn mixer_fields_are_written_and_required() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.ffp");
    let saved = project_data(&path);
    assert_eq!(saved["returns"], json!([]));
    assert_eq!(saved["tracks"][0]["sends"], json!([]));
    assert_eq!(saved["next_id"]["return"], 1);
    for (pointer, field) in [
        ("", "returns"),
        ("/tracks/0", "sends"),
        ("/next_id", "return"),
    ] {
        let mut data = saved.clone();
        data.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        write_project(&path, &data);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.contains(&format!("missing field `{field}`")),
            "{error}"
        );
    }
}

#[test]
fn return_and_send_validation_names_the_bad_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.ffp");
    let mut data = project_data(&path);
    data["returns"] = json!([{
        "id": "r1", "name": "verb", "volume_db": 0, "pan": 0, "muted": false,
        "effects": [{"id": "reverb1", "kind": "reverb", "params": {"mix": 1.0}}]
    }]);
    data["tracks"][0]["sends"] = json!([{"return": "r1", "level_db": -12}]);
    data["next_id"]["return"] = json!(2);
    for (pointer, replacement, id) in [
        ("/tracks/0/sends/0/return", json!("r9"), "r9"),
        ("/tracks/0/sends/0/level_db", json!(-61), "r1"),
        (
            "/tracks/0/sends",
            json!([{"return": "r1", "level_db": -12}, {"return": "r1", "level_db": -6}]),
            "r1",
        ),
        ("/returns/0/effects/0/kind", json!("osc"), "reverb1"),
        ("/returns/0/effects/0/params/mix", json!(1.1), "reverb1"),
        ("/returns/0/id", json!("r2"), "r2"),
        ("/returns/0/id", json!("r01"), "r01"),
        ("/returns/0/pan", json!(2), "r1"),
        ("/returns/0/volume_db", json!(7), "r1"),
    ] {
        let mut broken = data.clone();
        *broken.pointer_mut(pointer).unwrap() = replacement;
        write_project(&path, &broken);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(error.contains(id), "{pointer}: {error}");
    }
    data["returns"][0]["effects"][0]["params"]["mix"] = json!("1.0");
    write_project(&path, &data);
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);
    let saved = project_data_from_disk(&path);
    assert_eq!(saved["returns"][0]["effects"][0]["params"]["mix"], 1.0);
    assert_eq!(saved["tracks"][0]["sends"][0]["return"], "r1");
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Value {
    let cmd = Command::parse_text(name, args).expect("parse edit");
    serde_json::to_value(doc.execute(cmd).expect("apply edit")).expect("serialize reply")
}

fn fails(doc: &mut Document, name: &str, args: &[&str], code: &str) -> String {
    let before = doc.project().clone();
    let error = Command::parse_text(name, args)
        .and_then(|cmd| doc.execute(cmd))
        .expect_err("reject invalid edit");
    assert_eq!(error.code(), code);
    assert_eq!(doc.project(), &before);
    error.to_string()
}

#[test]
fn return_ids_and_initial_wet_effect_survive_history() {
    let mut doc = Document::new(Project::new("mix"));
    assert_eq!(
        edit(&mut doc, "return add", &["verb", "--effect", "reverb"]),
        json!({"return": "r1"})
    );
    let created = doc.project().clone();
    let ret = &created.returns()[0];
    assert_eq!(ret.name(), "verb");
    assert_eq!(ret.effects().len(), 1);
    assert_eq!(ret.effects()[0].id(), "reverb1");
    assert_eq!(
        ret.effects()[0].block().unwrap().value("mix"),
        Some(json!(1.0))
    );
    assert_eq!(
        serde_json::to_value(&created).unwrap()["next_id"]["return"],
        2
    );
    doc.undo().unwrap();
    assert_eq!(doc.project().returns(), []);
    doc.redo().unwrap();
    assert_eq!(doc.project(), &created);
    assert_eq!(edit(&mut doc, "return add", &[]), json!({"return": "r2"}));
    assert_eq!(doc.project().returns()[1].name(), "r2");
    edit(&mut doc, "return remove", &["r2"]);
    assert_eq!(edit(&mut doc, "return add", &[]), json!({"return": "r3"}));
}

#[test]
fn return_controls_and_effect_edits_use_catalog_checks() {
    let mut doc = Document::new(Project::new("mix"));
    fails(
        &mut doc,
        "return add",
        &["--effect", "osc"],
        "invalid_effect",
    );
    edit(&mut doc, "return add", &["verb", "--effect", "reverb"]);
    fails(&mut doc, "return volume", &["r1", "9"], "invalid_volume");
    fails(&mut doc, "return pan", &["r1", "2"], "invalid_pan");
    edit(&mut doc, "return volume", &["r1", "-6"]);
    edit(&mut doc, "return pan", &["r1", "0.5"]);
    edit(&mut doc, "return mute", &["r1"]);
    assert!(doc.project().returns()[0].muted());
    edit(&mut doc, "return mute", &["r1"]);
    let ret = &doc.project().returns()[0];
    assert!(!ret.muted());
    assert_eq!(ret.volume_db().to_bits(), (-6.0_f64).to_bits());
    assert_eq!(ret.pan().to_bits(), 0.5_f64.to_bits());

    fails(
        &mut doc,
        "return effect add",
        &["r1", "osc"],
        "invalid_effect",
    );
    fails(
        &mut doc,
        "return effect add",
        &["r1", "nope"],
        "invalid_patch",
    );
    edit(&mut doc, "return effect add", &["r1", "delay"]);
    assert_eq!(doc.project().returns()[0].effects()[1].id(), "delay1");
    fails(
        &mut doc,
        "return effect add",
        &["r1", "delay", "--id", "delay1"],
        "duplicate_block",
    );
    let error = fails(
        &mut doc,
        "return effect set",
        &["r1", "delay1.time", "9999"],
        "invalid_patch",
    );
    assert_eq!(error, "time must be between 0.01 and 2 s");
    edit(&mut doc, "return effect set", &["r1", "delay1.time", "0.5"]);
    assert_eq!(
        doc.project().returns()[0].effects()[1]
            .block()
            .unwrap()
            .value("time"),
        Some(json!(0.5))
    );
    edit(&mut doc, "return effect remove", &["r1", "delay1"]);
    assert_eq!(doc.project().returns()[0].effects().len(), 1);
    fails(
        &mut doc,
        "return effect remove",
        &["r1", "nope"],
        "unknown_block",
    );
    fails(
        &mut doc,
        "return effect set",
        &["r1", "nope.time", "0.5"],
        "unknown_block",
    );
    edit(&mut doc, "return effect add", &["r1", "delay"]);
    assert_eq!(doc.project().returns()[0].effects()[1].id(), "delay1");
}

#[test]
fn sends_are_unique_and_return_removal_undoes_as_one_step() {
    let mut doc = Document::new(Project::new("mix"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track add", &["keys"]);
    edit(&mut doc, "return add", &[]);
    edit(&mut doc, "return add", &[]);
    edit(&mut doc, "send set", &["t1", "r2", "-12"]);
    edit(&mut doc, "send set", &["t1", "r1", "-12"]);
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    edit(&mut doc, "send set", &["t2", "r1", "-9"]);
    assert_eq!(
        serde_json::to_value(doc.project().tracks()[0].sends()).unwrap(),
        json!([
            {"return": "r1", "level_db": -6.0}, {"return": "r2", "level_db": -12.0}
        ])
    );
    fails(&mut doc, "send set", &["t1", "r9", "-6"], "unknown_return");
    fails(&mut doc, "send set", &["t1", "r1", "7"], "invalid_volume");
    let error = fails(
        &mut doc,
        "send set",
        &["t1", "t1", "-6"],
        "invalid_argument",
    );
    assert!(error.contains("expected an ID such as r1"));
    edit(&mut doc, "send remove", &["t1", "r2"]);
    fails(&mut doc, "send remove", &["t1", "r2"], "unknown_send");
    let before = doc.project().clone();
    edit(&mut doc, "return remove", &["r1"]);
    assert_eq!(doc.project().returns()[0].id(), "r2");
    assert!(
        doc.project()
            .tracks()
            .iter()
            .all(|track| track.sends().is_empty())
    );
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn effect_chain_preserves_legacy_bytes_and_round_trips_clap_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.ffp");
    let mut doc = Document::new(Project::new("mix"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(&mut doc, "return add", &["verb", "--effect", "reverb"]);
    doc.project().save(&path).unwrap();
    let legacy = fs::read_to_string(&path).unwrap();
    assert!(legacy.contains(concat!(
        "        {\n",
        "          \"id\": \"reverb1\",\n",
        "          \"kind\": \"reverb\",\n",
        "          \"params\": {\n",
        "            \"mix\": 1.0\n",
        "          }\n",
        "        }",
    )));
    Project::load(&path).unwrap().save(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy);

    assert_eq!(
        edit(
            &mut doc,
            "return effect add",
            &["r1", "clap", "--plugin", "ff.effect"]
        ),
        json!({"return": "r1", "effect": "i2"})
    );
    let original = doc.project().clone();
    edit(&mut doc, "return effect bypass", &["r1", "reverb1", "on"]);
    let bypassed = doc.project().clone();
    fails(
        &mut doc,
        "return effect move",
        &["r1", "i2", "3"],
        "invalid_position",
    );
    edit(&mut doc, "return effect move", &["r1", "i2", "1"]);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &bypassed);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &original);
    doc.redo().unwrap();
    doc.redo().unwrap();
    doc.project().save(&path).unwrap();

    let mut data = project_data_from_disk(&path);
    assert_eq!(
        data["returns"][0]["effects"],
        json!([
            {"id": "i2", "kind": "clap", "bypassed": false, "clap_id": "ff.effect"},
            {"id": "reverb1", "kind": "reverb", "bypassed": true, "params": {"mix": 1.0}}
        ])
    );
    data["returns"][0]["effects"][0]["state"] = json!("AP+A");
    write_project(&path, &data);
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(project_data_from_disk(&path), data);
    assert_eq!(Project::load(&path).unwrap(), project);

    for (pointer, invalid) in [
        ("/returns/0/effects/0/id", json!("i1")),
        ("/returns/0/effects/0/clap_id", json!("")),
        ("/returns/0/effects/1/id", json!("i2")),
        (
            "/returns/0/effects/0/state",
            json!("AAAA".repeat(16 * 1024 * 1024 / 3 + 1)),
        ),
    ] {
        let mut broken = data.clone();
        *broken.pointer_mut(pointer).unwrap() = invalid;
        write_project(&path, &broken);
        assert!(Project::load(&path).is_err(), "accepted {pointer}");
    }
}

fn project_data_from_disk(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read test project")).expect("read project JSON")
}
