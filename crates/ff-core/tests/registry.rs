//! The command catalog and its two input forms.

use std::collections::BTreeSet;

use ff_core::{Command, Kind, registry};
use serde_json::json;

#[test]
fn examples_parse_and_map_to_unique_specs() {
    let mut names = BTreeSet::new();
    for spec in registry() {
        assert!(names.insert(spec.name), "duplicate {}", spec.name);
        let example = spec.example.strip_prefix("fast-forward ").unwrap();
        let args = example.strip_prefix(spec.name).unwrap();
        // The CLI handles this output flag before the command parser sees its arguments.
        let args = args.strip_suffix(" --json").unwrap_or(args);
        let args = args.split_whitespace().collect::<Vec<_>>();
        let cmd = Command::parse_text(spec.name, &args).unwrap();
        assert!(std::ptr::eq(cmd.spec(), spec), "{}", spec.name);
        let wire = serde_json::to_value(&cmd).unwrap();
        assert_eq!(Command::parse_wire(wire).unwrap(), cmd);
    }
}

#[test]
fn import_ableton_round_trips_named_paths_and_repeated_search_roots() {
    let cmd = Command::parse_text(
        "import ableton",
        &[
            "Demo Set.als",
            "--out",
            "converted",
            "--project-dir",
            "Live Project",
            "--search-dir",
            "media one",
            "--search-dir=media two",
            "--patch-map",
            "patches.json",
            "--automation-map",
            "automation.json",
        ],
    )
    .unwrap();
    let wire = serde_json::to_value(&cmd).unwrap();
    assert_eq!(Command::parse_wire(wire.clone()).unwrap(), cmd);
    assert_eq!(wire["args"]["project-dir"], "Live Project");
    assert_eq!(
        wire["args"]["search-dir"],
        json!(["media one", "media two"])
    );
    assert_eq!(wire["args"]["patch-map"], "patches.json");
    assert_eq!(wire["args"]["automation-map"], "automation.json");
}

#[test]
fn scale_detect_accepts_only_track_and_clip_ids_in_both_parsers() {
    for (target, valid) in [
        ("t1", true),
        ("c2", true),
        ("t", false),
        ("c-2", false),
        ("r1", false),
    ] {
        let text = Command::parse_text("scale detect", &[target]);
        let wire = Command::parse_wire(json!({"cmd":"scale detect","args":{"target":target}}));
        if valid {
            let command = text.unwrap();
            assert_eq!(wire.unwrap(), command);
            assert_eq!(command.spec().kind, Kind::Query);
            assert_eq!(
                serde_json::to_value(command.spec().params[0].ty).unwrap()["type"],
                "track_or_clip"
            );
        } else {
            let text = text.unwrap_err();
            assert_eq!(text.code(), "invalid_argument");
            assert_eq!(wire.unwrap_err().message(), text.message());
        }
    }
}

#[test]
fn filter_preview_options_stay_omitted_in_both_parsers() {
    let expected = Command::PatchAudition {
        patch: "factory:init".into(),
        pitch: None,
        vel: Some(100),
        length: None,
        track: None,
    };
    assert_eq!(
        Command::parse_text("patch audition", &["factory:init", "--vel", "100"]).unwrap(),
        expected
    );
    assert_eq!(
        Command::parse_wire(
            json!({"cmd":"patch audition","args":{"patch":"factory:init","vel":100}})
        )
        .unwrap(),
        expected
    );
}

#[test]
fn kit_pad_uses_pitch_in_text_and_wire() {
    let text = Command::parse_text(
        "kit pad set",
        &[
            "beats",
            "C2",
            "init",
            "--pitch",
            "D4",
            "--label",
            "Deep kick",
        ],
    )
    .unwrap();
    let wire = Command::parse_wire(json!({
        "cmd":"kit pad set",
        "args":{"kit":"beats","note":36,"patch":"init","pitch":62,"label":"Deep kick"}
    }))
    .unwrap();
    assert_eq!(text, wire);
    assert_eq!(text.spec().kind, Kind::Edit);
    assert!(
        Command::parse_wire(json!({
            "cmd":"kit pad remove", "args":{"kit":"beats","note":128}
        }))
        .is_err()
    );
}

#[test]
fn text_and_wire_share_values_and_errors() {
    let text_missing = Command::parse_text("note remove", &[]).unwrap_err();
    let wire_missing = Command::parse_wire(json!({"cmd": "note remove"})).unwrap_err();
    assert_eq!(text_missing.message(), wire_missing.message());

    let text = Command::parse_text("note add", &["t1", "C4", "0.5", "1"]).unwrap();
    let wire = Command::parse_wire(
        json!({"cmd":"note add","args":{"track":"t1","pitch":60,"start":0.5,"length":1}}),
    )
    .unwrap();
    assert_eq!(text, wire);

    for (args, wire) in [
        (
            vec!["t1", "H9", "0", "1"],
            json!({"track":"t1","pitch":"H9","start":0,"length":1}),
        ),
        (
            vec!["t1", "60", "0", "1", "--vel", "128"],
            json!({"track":"t1","pitch":60,"start":0,"length":1,"vel":128}),
        ),
    ] {
        let text = Command::parse_text("note add", &args).unwrap_err();
        let wire = Command::parse_wire(json!({"cmd":"note add","args":wire})).unwrap_err();
        assert_eq!(text.code(), wire.code());
        assert_eq!(text.message(), wire.message());
        assert_eq!(text.hint(), wire.hint());
    }
}
