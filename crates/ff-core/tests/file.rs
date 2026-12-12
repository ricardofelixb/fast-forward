//! The on-disk project format.

use std::fs;

use ff_core::{CatalogKind, Command, Document, FileError, Project};
use serde_json::{Value, json};
use tempfile::tempdir;

#[test]
fn saved_projects_round_trip_and_keep_allocating_ids() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::TrackAdd {
        name: Some("lead".into()),
        patch: None,
        audio: false,
        position: None,
    })
    .unwrap();
    for (pitch, start) in [
        ("C4", "1"),
        ("G4", "0.501"),
        ("C4", "0.501"),
        ("C4", "0.501"),
    ] {
        doc.execute(Command::NoteAdd {
            track: "t1".into(),
            pitch: pitch.parse().unwrap(),
            start: start.parse().unwrap(),
            length: "1".parse().unwrap(),
            vel: 100,
        })
        .unwrap();
    }
    doc.project().save(&path).unwrap();
    let saved = fs::read(&path).unwrap();
    let json: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(json["format"], "fast-forward");
    assert_eq!(json["format_version"], 2);
    assert!(json.get("kits").is_none());
    let order = json["tracks"][0]["clips"][0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(order, ["n3", "n4", "n2", "n1"]);

    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), saved);
    let mut doc = Document::new(project);
    doc.execute(Command::TrackAdd {
        name: None,
        patch: None,
        audio: false,
        position: None,
    })
    .unwrap();
    assert_eq!(doc.project().tracks()[1].id(), "t2");
    doc.execute(Command::NoteAdd {
        track: "t2".into(),
        pitch: "C4".parse().unwrap(),
        start: "0".parse().unwrap(),
        length: "1".parse().unwrap(),
        vel: 100,
    })
    .unwrap();
    assert_eq!(doc.project().tracks()[1].notes()[0].id(), "n5");
}

#[test]
fn four_band_eq_files_keep_their_bands_and_save_as_eight() {
    let fixture = include_str!("fixtures/four-band-eq.ffp");
    let dir = tempdir().unwrap();
    let path = dir.path().join("eq.ffp");
    fs::write(&path, fixture).unwrap();
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let original: Value = serde_json::from_str(fixture).unwrap();
    let bands = saved["tracks"][0]["inserts"][0]["bands"]
        .as_array()
        .unwrap();
    assert_eq!(saved["format_version"], 2);
    assert_eq!(bands.len(), 8);
    assert_eq!(
        bands[..4],
        *original["tracks"][0]["inserts"][0]["bands"]
            .as_array()
            .unwrap()
    );
    assert_eq!(
        bands[4..],
        [
            json!({"kind":"peak", "q":1.0, "frequency_hz":1280.0, "gain_db":0.0}),
            json!({"kind":"peak", "q":1.0, "frequency_hz":2560.0, "gain_db":0.0}),
            json!({"kind":"peak", "q":1.0, "frequency_hz":5120.0, "gain_db":0.0}),
            json!({"kind":"high_shelf", "frequency_hz":10000.0, "gain_db":0.0}),
        ]
    );
    assert_eq!(Project::load(&path).unwrap(), project);
}

#[test]
fn eq_files_reject_other_band_counts() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("eq.ffp");
    for count in [3, 9] {
        let mut input: Value =
            serde_json::from_str(include_str!("fixtures/four-band-eq.ffp")).unwrap();
        let bands = input["tracks"][0]["inserts"][0]["bands"]
            .as_array_mut()
            .unwrap();
        bands.resize(count, bands[0].clone());
        fs::write(&path, input.to_string()).unwrap();
        assert!(matches!(Project::load(&path), Err(FileError::Json(_))));
    }
}

#[test]
fn a_pre_growth_project_keeps_its_shadowing_patch() {
    // Model a catalog addition with today's pad and a frozen local graph.
    let original = include_bytes!("fixtures/pre-growth.ffp");
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    fs::write(&path, original).unwrap();
    let project = Project::load(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(project.tracks()[0].patch(), Some("pad"));
    let local = project.patch(project.tracks()[0].patch().unwrap()).unwrap();
    assert!(std::ptr::eq(local, project.patches()[0].as_ref()));
    assert_ne!(local, project.patch("factory:pad").unwrap());

    let mut doc = Document::new(project);
    assert_eq!(doc.revision(), 0);
    for (cmd, args, error) in [
        ("patch remove", vec!["pad"], "used by t1"),
        ("patch remove", vec!["factory:pad"], "factory patch"),
        (
            "block set",
            vec!["factory:pad", "osc1.semi", "0"],
            "factory patch",
        ),
        ("patch new", vec!["pad"], "already exists"),
    ] {
        let failure = doc
            .execute(Command::parse_text(cmd, &args).unwrap())
            .unwrap_err();
        assert!(failure.message().contains(error), "{failure}");
    }
    for (cmd, args) in [
        ("block set", vec!["pad", "osc1.semi", "0"]),
        ("patch new", vec!["local-copy", "--from", "pad"]),
        ("patch new", vec!["factory-copy", "--from", "factory:pad"]),
        ("track patch", vec!["t2", "factory:pad"]),
    ] {
        doc.execute(Command::parse_text(cmd, &args).unwrap())
            .unwrap();
    }
    let project = doc.project();
    assert_eq!(
        project.patch("local-copy").unwrap().blocks(),
        project.patch("pad").unwrap().blocks()
    );
    assert_eq!(
        project.patch("factory-copy").unwrap().blocks(),
        project.patch("factory:pad").unwrap().blocks()
    );
    project.save(&path).unwrap();
    let reloaded = Project::load(&path).unwrap();
    assert_eq!(project, &reloaded);
    let mut doc = Document::new(reloaded);
    for (cmd, args) in [
        ("patch rename", vec!["pad", "former-pad"]),
        ("patch new", vec!["spare"]),
        ("track patch", vec!["t1", "spare"]),
        ("patch remove", vec!["former-pad"]),
    ] {
        doc.execute(Command::parse_text(cmd, &args).unwrap())
            .unwrap();
        assert_eq!(doc.project().tracks()[1].patch(), Some("factory:pad"));
        if cmd == "patch rename" {
            assert_eq!(doc.project().tracks()[0].patch(), Some("former-pad"));
            doc.undo().unwrap();
            assert_eq!(doc.project().tracks()[0].patch(), Some("pad"));
            assert_eq!(doc.project().tracks()[1].patch(), Some("factory:pad"));
            doc.redo().unwrap();
        }
    }
}

#[test]
fn shadowing_files_still_reject_duplicate_names_and_bad_references() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pre-growth.ffp")).unwrap();
    let mut input = fixture.clone();
    input["patches"] = json!([fixture["patches"][0], fixture["patches"][0]]);
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("duplicate")
    );

    for reference in [
        "",
        "factory:",
        ":init",
        "project:init",
        "factory:factory:init",
        "factory:Init",
        "factory:missing",
    ] {
        let mut input = fixture.clone();
        input["tracks"][0]["patch"] = json!(reference);
        fs::write(&path, input.to_string()).unwrap();
        let error = Project::load(&path).unwrap_err();
        assert!(matches!(error, FileError::Patch(_)), "{reference}: {error}");
        assert!(
            error.to_string().contains(&format!("{reference:?}")),
            "{error}"
        );
    }

    let mut invalid_name = fixture;
    invalid_name["patches"][0]["name"] = json!("factory:pad");
    fs::write(&path, invalid_name.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("lowercase letters")
    );
}

#[test]
fn patch_destinations_are_literal_names_even_on_import() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("bad.ffpatch");
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pre-growth.ffp")).unwrap();
    let mut doc = Document::new(Project::new("song"));
    for (file_name, as_name, diagnostic) in [
        ("factory:pad", Some("replacement"), "lowercase"),
        ("legit", Some("factory:pad"), "lowercase"),
        ("pad", None, "already exists"),
    ] {
        let mut patch = fixture["patches"][0].clone();
        patch["name"] = json!(file_name);
        patch["format"] = json!("fast-forward-patch");
        patch["format_version"] = json!(1);
        fs::write(&file, patch.to_string()).unwrap();
        let error = doc
            .execute(Command::PatchImport {
                file: file.to_string_lossy().into_owned(),
                r#as: as_name.map(str::to_owned),
            })
            .unwrap_err();
        assert!(error.message().contains(diagnostic), "{error}");
    }
    doc.execute(Command::parse_text("patch new", &["local"]).unwrap())
        .unwrap();
    for (cmd, args) in [
        ("patch new", vec!["factory:local"]),
        ("patch rename", vec!["local", "factory:local"]),
        ("patch rename", vec!["local", "pad"]),
    ] {
        assert!(
            doc.execute(Command::parse_text(cmd, &args).unwrap())
                .is_err()
        );
    }
}

#[test]
fn kit_export_keeps_factory_kit_targets_and_will_not_overwrite() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("kit.json");
    let project = Project::new("song");
    let kit = project
        .catalog()
        .find(|entry| entry.kind() == CatalogKind::Kit)
        .unwrap();
    let reference = kit.id.reference();
    project.export_kit(&reference, &file).unwrap();
    let original = fs::read(&file).unwrap();
    let contents: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(contents["patches"], json!([]));
    for pad in contents["kit"]["pads"].as_array().unwrap() {
        assert!(pad["patch"].as_str().unwrap().starts_with("factory:"));
    }
    assert!(project.export_kit(&reference, &file).is_err());
    assert_eq!(fs::read(&file).unwrap(), original);
}

#[test]
fn kit_export_refuses_non_factory_sample_files() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("kit.json");
    let mut doc = Document::new(Project::new("song"));
    for (command, args) in [
        ("patch new", &["hit"][..]),
        ("block add", &["hit", "sampler"]),
        ("sample set", &["hit", "sampler1", "audio/hit.wav"]),
        ("kit new", &["beats"]),
        ("kit pad set", &["beats", "36", "hit"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let error = doc.project().export_kit("beats", &file).unwrap_err();
    assert_eq!(
        error.message(),
        "patch \"hit\" uses non-factory sample \"audio/hit.wav\""
    );
    assert!(!file.exists());
}

#[test]
fn bare_legacy_factory_references_and_explicit_assignments_round_trip() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    let names = ["init", "pad", "sub-bass", "pluck", "lead", "keys"];
    for (index, name) in names.into_iter().enumerate() {
        doc.execute(Command::TrackAdd {
            name: None,
            patch: (index != 0).then(|| name.into()),
            audio: false,
            position: None,
        })
        .unwrap();
    }
    doc.project().save(&path).unwrap();
    let project = Project::load(&path).unwrap();
    for (track, name) in project.tracks().iter().zip(names) {
        assert_eq!(track.patch(), Some(name));
        assert!(std::ptr::eq(
            project.patch(name).unwrap(),
            project.patch(&format!("factory:{name}")).unwrap()
        ));
    }
    let mut doc = Document::new(project);
    doc.execute(Command::TrackPatch {
        track: "t1".into(),
        patch: "factory:init".into(),
    })
    .unwrap();
    doc.project().save(&path).unwrap();
    assert_eq!(
        Project::load(&path).unwrap().tracks()[0].patch(),
        Some("factory:init")
    );
    let error = doc.project().patch("factory:missing").unwrap_err();
    assert!(
        error
            .message()
            .contains("unknown patch \"factory:missing\"")
    );
}

fn v2() -> Value {
    json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "master": {"volume_db": 0.0, "limiter": true},
        "tracks": [
            {"id":"t1", "name":"lead", "kind":"notes", "volume_db":0, "muted":false, "pan":0.0, "soloed":false, "sends":[], "automation":[], "clips":[
                {"id":"c1", "start":4, "length":16, "loops":1, "audio":null, "notes":[
                    {"id":"n2", "pitch":64, "start":17.5, "length":1, "vel":100},
                    {"id":"n1", "pitch":60, "start":5, "length":1, "vel":100}
                ]}
            ]},
            {"id":"t2", "name":"empty", "kind":"notes", "volume_db":0, "muted":false, "pan":0.0, "soloed":false, "sends":[], "automation":[], "clips":[]}
        ],
        "returns": [],
        "next_id": {"track":3,"note":3,"clip":3,"return":1}
    })
}

#[test]
fn v2_native_fixture_references_stay_strings_on_save() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for fixture in [
        include_str!("fixtures/pre-growth.ffp"),
        include_str!("fixtures/kit-catalog.ffp"),
    ] {
        let original: Value = serde_json::from_str(fixture).unwrap();
        fs::write(&path, fixture).unwrap();
        let project = Project::load(&path).unwrap();
        project.save(&path).unwrap();
        assert_eq!(Project::load(&path).unwrap(), project);
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["format_version"], 2);
        for (saved, original) in saved["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .zip(original["tracks"].as_array().unwrap())
        {
            assert!(saved["patch"].is_string());
            assert_eq!(saved["patch"], original["patch"]);
        }
    }
}

#[test]
fn v2_round_trips_clap_assignments_without_installed_plugins() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = v2();
    let assignment = json!({"clap_id":"not.installed", "state":"AP+A"});
    input["tracks"][0]["patch"] = assignment.clone();
    fs::write(&path, input.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["format_version"], 2);
    assert_eq!(saved["tracks"][0]["patch"], assignment);

    for (kind, id, diagnostic) in [
        ("notes", "", "empty CLAP ID"),
        ("audio", "not.installed", "audio track t2 cannot use CLAP"),
    ] {
        input["tracks"][1]["kind"] = json!(kind);
        input["tracks"][1]["patch"] = json!({"clap_id":id});
        fs::write(&path, input.to_string()).unwrap();
        assert!(
            matches!(Project::load(&path), Err(FileError::Patch(error)) if error.contains(diagnostic))
        );
    }
}

#[test]
fn v2_song_without_inserts_or_master_effects_saves_byte_identical() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let bytes = include_bytes!("fixtures/pre-clap-inserts.ffp");
    fs::write(&path, bytes).unwrap();
    let project = Project::load(&path).unwrap();
    assert_eq!(project.master().effects(), []);
    project.save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn v2_round_trips_clap_insert_state_without_installed_plugins() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = v2();
    let inserts = json!([
        {"id":"i1", "kind":"clap", "bypassed":false, "clap_id":"not.installed", "state":"AP+A"},
        {"id":"i2", "kind":"clap", "bypassed":true, "clap_id":"also.not.installed"}
    ]);
    input["tracks"][0]["inserts"] = inserts.clone();
    input["next_id"]["insert"] = json!(3);
    fs::write(&path, input.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["inserts"], inserts);
    assert_eq!(Project::load(&path).unwrap(), project);

    input["tracks"][0]["inserts"][0]["clap_id"] = json!(" ");
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        matches!(Project::load(&path), Err(FileError::Patch(error)) if error.contains("empty CLAP ID"))
    );

    input["tracks"][0]["inserts"][0]["clap_id"] = json!("not.installed");
    // The encoded length still fits, but the decoded length is one byte over the limit.
    let encoded = "AAAA".repeat((16 * 1024 * 1024_usize).div_ceil(3) - 1) + "AAA=";
    input["tracks"][0]["inserts"][0]["state"] = json!(encoded);
    fs::write(&path, input.to_string()).unwrap();
    let error = Project::load(&path).unwrap_err();
    assert!(matches!(error, FileError::Json(_)));
    assert!(error.to_string().contains("CLAP state exceeds 16 MiB"));
}

fn project_with_lanes() -> Value {
    let mut input = v2();
    input["tracks"][0]["automation"] = json!([
        {"target": "volume", "enabled": true, "points": [
            {"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": -60.0}
        ]},
        {"target": "future", "enabled": true, "points": [{"beat": 1.0, "value": 440.0}]}
    ]);
    input["tracks"][1]["automation"] = json!([]);
    input
}

#[test]
fn automation_round_trips_and_is_required() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = project_with_lanes();
    input["tracks"][0]["automation"][1]["enabled"] = json!(false);
    fs::write(&path, input.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for i in [0, 1] {
        assert_eq!(
            saved["tracks"][i]["automation"],
            input["tracks"][i]["automation"]
        );
    }

    input["tracks"][1]
        .as_object_mut()
        .unwrap()
        .remove("automation");
    fs::write(&path, input.to_string()).unwrap();
    let error = Project::load(&path).unwrap_err();
    assert!(matches!(error, FileError::Json(_)));
    assert!(error.to_string().contains("missing field `automation`"));
}

#[test]
fn saved_parameter_lane_round_trips_and_requires_an_in_range_descriptor() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = project_with_lanes();
    let lane = json!({
        "target": "param:1", "enabled": false, "points": [{"beat": 1.0, "value": 1.0}],
        "param": {"plugin": "not.installed", "name": "Level", "module": "Amp",
                  "min": 0.0, "max": 1.0, "default": 0.5, "stepped": false}
    });
    input["tracks"][0]["automation"][1] = lane.clone();
    for patch in [json!({"clap_id": "not.installed"}), json!("pad")] {
        input["tracks"][0]["patch"] = patch;
        fs::write(&path, input.to_string()).unwrap();
        let project = Project::load(&path).unwrap();
        project.save(&path).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["tracks"][0]["automation"][1], lane);
        assert_eq!(Project::load(&path).unwrap(), project);
    }
    for (field, replacement, diagnostic) in [
        ("/param", json!(null), "has no parameter descriptor"),
        ("/points/0/value", json!(1.01), "takes 0 to 1"),
    ] {
        let mut bad = input.clone();
        *bad["tracks"][0]["automation"][1]
            .pointer_mut(field)
            .unwrap() = replacement;
        fs::write(&path, bad.to_string()).unwrap();
        let error = Project::load(&path).unwrap_err();
        assert!(matches!(error, FileError::Automation(message)
            if message == format!("t1 param:1 automation {diagnostic}")));
    }
}

#[test]
fn saved_cutoff_range_is_checked_even_when_the_lane_is_unresolved() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = v2();
    input["kits"] = json!([{"name": "drums", "pads": []}]);
    input["tracks"][0]["automation"] = json!([
        {"target": "filter1.cutoff", "enabled": false, "points": [{"beat": 1.0, "value": -5.0}]}
    ]);
    for patch in ["pad", "drums"] {
        input["tracks"][0]["patch"] = json!(patch);
        for value in [-5.0, 20_001.0] {
            input["tracks"][0]["automation"][0]["points"][0]["value"] = json!(value);
            fs::write(&path, input.to_string()).unwrap();
            let result = Project::load(&path);
            let message = "t1 filter1.cutoff automation takes 20 to 20000 Hz";
            assert!(
                matches!(&result, Err(FileError::Automation(error)) if error == message),
                "{patch} accepted {value} Hz or returned the wrong error: {result:?}"
            );
        }
    }
}

#[test]
fn valid_unresolved_cutoff_and_unknown_targets_round_trip_unchanged() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = v2();
    input["kits"] = json!([{"name": "drums", "pads": []}]);
    input["tracks"][0]["patch"] = json!("drums");
    let lanes = json!([
        {"target": "filter1.cutoff", "enabled": false, "points": [
            {"beat": 1.0, "value": 20.0}, {"beat": 2.0, "value": 20000.0}
        ]},
        {"target": "future.filter.cutoff", "enabled": true, "points": [{"beat": 1.0, "value": -5.0}]}
    ]);
    input["tracks"][0]["automation"] = lanes.clone();
    fs::write(&path, input.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["automation"], lanes);
}

#[test]
fn malformed_lanes_name_the_track_and_target() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let base = project_with_lanes();
    let mut duplicate = base.clone();
    duplicate["tracks"][0]["automation"][1]["target"] = json!("volume");
    let mut invalid = vec![duplicate.to_string()];
    for (path, replacement) in [
        ("/points", json!([])),
        ("/points/0/beat", json!(-1.0)),
        ("/points/0/beat", json!(-0.0001)),
        ("/points/0/beat", json!(33.0)),
        ("/points/1/beat", json!(0.0001)),
        ("/points/0/value", json!(6.1)),
        ("/points/0/value", json!(-60.1)),
        ("/points/0/value", json!(null)),
    ] {
        let mut input = base.clone();
        *input["tracks"][0]["automation"][0]
            .pointer_mut(path)
            .unwrap() = replacement;
        invalid.push(input.to_string());
    }
    invalid.push(base.to_string().replace("\"value\":0.0", "\"value\":1e400"));
    for input in invalid {
        fs::write(&path, &input).unwrap();
        let error = Project::load(&path).unwrap_err();
        assert!(
            matches!(error, FileError::Automation(_)),
            "{input}: {error}"
        );
        assert!(error.to_string().contains("t1"));
        assert!(error.to_string().contains("volume"));
    }
}

#[test]
fn shared_kit_round_trips_with_automation_and_sorted_pads() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = project_with_lanes();
    input["tracks"][0]["automation"][1]["enabled"] = json!(false);
    input["tracks"][0]["patch"] = json!("drums");
    input["kits"] = json!([{ "name": "drums", "pads": [
        { "note": 127, "label": "High", "patch": "factory:init", "pitch": 127 },
        { "note": 0, "label": "Low", "patch": "factory:init", "pitch": 127 }
    ] }, { "name": "empty", "pads": [] }]);
    fs::write(&path, input.to_string()).unwrap();
    let mut doc = Document::new(Project::load(&path).unwrap());
    doc.execute(Command::TrackPatch {
        track: "t2".into(),
        patch: "drums".into(),
    })
    .unwrap();
    doc.project().save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][0]["patch"], "drums");
    assert_eq!(saved["tracks"][1]["patch"], "drums");
    assert_eq!(
        saved["tracks"][0]["automation"],
        input["tracks"][0]["automation"]
    );
    assert_eq!(saved["kits"][0]["pads"][0]["note"], 0);
    assert_eq!(saved["kits"][0]["pads"][1]["note"], 127);
    assert_eq!(*doc.project(), Project::load(&path).unwrap());
}

#[test]
fn invalid_kit_files_fail_even_without_assigned_tracks() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let base = v2();
    let pad = json!({ "note": 36, "label": "Kick", "patch": "init", "pitch": 60 });
    for (field, value, expected) in [
        ("label", json!(""), "1 to 32 characters"),
        ("note", json!(-1), "PitchInput"),
        ("pitch", json!(128), "MIDI"),
        ("label", json!("é".repeat(33)), "1 to 32 characters"),
        ("patch", json!("gone"), "unknown patch"),
        ("patch", json!("factory:missing"), "unknown patch"),
        ("patch", json!("factory:drums"), "not a patch"),
        ("patch", json!("factory: init"), "unknown patch"),
        ("patch", json!("factory:factory:init"), "unknown patch"),
        ("patch", json!("drums"), "not a patch"),
        ("patch", json!("nested"), "not a patch"),
    ] {
        let mut bad = pad.clone();
        bad[field] = value;
        let mut input = base.clone();
        input["kits"] =
            json!([{ "name": "drums", "pads": [bad] }, { "name": "nested", "pads": [] }]);
        fs::write(&path, input.to_string()).unwrap();
        let err = Project::load(&path).unwrap_err();
        assert!(err.to_string().contains(expected), "{field}: {err}");
    }
    let mut input = base;
    let mut duplicate = pad.clone();
    duplicate["label"] = json!("Other");
    let nine: Vec<_> = (0..9)
        .map(|note| {
            let mut pad = pad.clone();
            pad["note"] = json!(note);
            pad
        })
        .collect();
    for (kits, expected) in [
        (
            json!([{ "name": "drums", "pads": [pad, duplicate] }]),
            "duplicate receive note",
        ),
        (json!([{ "name": "drums", "pads": nine }]), "at most 8 pads"),
        (json!([{ "name": "Bad Name", "pads": [] }]), "kit name"),
        (
            json!([{ "name": "drums", "pads": [] }, { "name": "drums", "pads": [] }]),
            "duplicate sound name",
        ),
    ] {
        input["kits"] = kits;
        fs::write(&path, input.to_string()).unwrap();
        let err = Project::load(&path).unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
    }
    input["kits"] = json!([{ "name": "drums", "pads": [] }]);
    input["patches"] = json!([{ "name": "drums", "blocks": [], "cables": [] }]);
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("duplicate sound name")
    );
    input["patches"] = json!([]);
    input["tracks"][1]["kind"] = json!("audio");
    input["tracks"][1]["patch"] = json!("drums");
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("audio track")
    );
}

#[test]
fn master_is_required_and_its_volume_must_be_valid() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let mut input = v2();
    input["master"]["volume_db"] = json!(9.0);
    fs::write(&path, input.to_string()).unwrap();
    assert_eq!(
        Project::load(&path).unwrap_err().to_string(),
        "invalid project: master volume must be from -60 to 6 dB"
    );
    input.as_object_mut().unwrap().remove("master");
    fs::write(&path, input.to_string()).unwrap();
    assert!(
        Project::load(&path)
            .unwrap_err()
            .to_string()
            .contains("missing field `master`")
    );
}

#[test]
fn rejects_bad_note_data() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    for (field, value) in [("length", 0), ("start", -1), ("vel", 0)] {
        let mut input = v2();
        input["tracks"][0]["clips"][0]["notes"][0][field] = json!(value);
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(
            Project::load(&path).unwrap_err().to_string(),
            "invalid project: note has an invalid start, length, or velocity"
        );
    }
}

#[test]
fn v2_rejects_bad_windows_and_checks_clip_ids_across_tracks() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bad.ffp");
    let base = v2();
    fs::write(&path, base.to_string()).unwrap();
    let project = Project::load(&path).unwrap();
    assert_eq!(project.tracks()[0].notes()[0].id(), "n1");

    let mut outside = base.clone();
    outside["tracks"][0]["clips"][0]["length"] = json!(1);
    let mut overlap = base.clone();
    overlap["tracks"][0]["clips"]
        .as_array_mut()
        .unwrap()
        .insert(
            0,
            json!({"id":"c2", "start":8, "length":4, "loops":1, "audio":null, "notes":[]}),
        );
    let mut duplicate = base;
    duplicate["tracks"][1]["clips"] =
        json!([{"id":"c1", "start":0, "length":4, "loops":1, "audio":null, "notes":[]}]);
    for (input, error) in [
        (outside, "note starts outside its clip"),
        (overlap, "clips overlap on a track"),
        (
            duplicate,
            "duplicate or invalid ID, or inconsistent next ID counter",
        ),
    ] {
        fs::write(&path, input.to_string()).unwrap();
        assert_eq!(
            Project::load(&path).unwrap_err().to_string(),
            format!("invalid project: {error}")
        );
    }
}

#[test]
fn projects_with_the_original_loop_key_still_load() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    fs::write(
        &path,
        r#"{
        "format":"fast-forward", "format_version":2, "name":"song", "tempo":120,
        "loop":{"enabled":true,"start":0,"end":4}, "master":{"volume_db":0.0,"limiter":true},
        "tracks":[], "returns":[], "next_id":{"track":1,"note":1,"clip":1,"return":1}
    }"#,
    )
    .unwrap();
    let project = Project::load(&path).unwrap();
    assert!(project.loop_region().enabled());
    assert_eq!(project.loop_region().end(), "4".parse().unwrap());
}

#[test]
fn foreign_and_unsupported_files_are_reported_before_decoding_the_project() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for (data, error) in [
        (
            r#"{"format":"another-app","format_version":1}"#,
            "not a Fast Forward project",
        ),
        (
            r#"{"format":"fast-forward","format_version":1}"#,
            "unsupported project format version 1; expected 2",
        ),
        (
            r#"{"format":"fast-forward","format_version":3}"#,
            "unsupported project format version 3; expected 2",
        ),
    ] {
        fs::write(&path, data).unwrap();
        assert!(
            Project::load(&path)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }
}
