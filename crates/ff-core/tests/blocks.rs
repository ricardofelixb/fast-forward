//! The public block catalog.
use std::collections::BTreeSet;

use ff_core::{BlockKind, BlockParamType, Command, Document, Project, block_catalog};
use serde_json::json;

#[test]
fn sampler_catalog_and_saved_settings() {
    let catalog = serde_json::to_value(block_catalog()).unwrap();
    let sampler = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|spec| spec["kind"] == "sampler");
    let sampler = sampler.expect("sampler is in the catalog");
    assert_eq!(sampler["scope"], "voice");
    assert_eq!(sampler["inputs"], json!([]));
    assert_eq!(sampler["outputs"], json!(["out"]));
    let params = sampler["params"].as_array().unwrap();
    assert_eq!(params.len(), 3);
    assert_eq!(params[0]["type"], "sample");
    assert_eq!(params[0]["default"], "");
    assert_eq!(params[1]["values"], json!(["pitched", "drum"]));
    assert_eq!(params[2]["default"], 60);

    let mut doc = Document::new(Project::new("song"));
    for (name, args) in [
        ("patch new", &["mypad"][..]),
        ("block add", &["mypad", "sampler"]),
        ("block set", &["mypad", "sampler1.key", "C3"]),
        ("block set", &["mypad", "sampler1.mode", "drum"]),
        (
            "block set",
            &["mypad", "sampler1.sample", "audio/choir.wav"],
        ),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    for (param, value, code) in [
        ("sample", "/abs.wav", "invalid_command"),
        ("sample", "audio/../outside.wav", "invalid_command"),
        ("sample", "factory:nope", "unknown_sample"),
        ("key", "128", "invalid_patch"),
    ] {
        let cmd = Command::parse_text("block set", &["mypad", &format!("sampler1.{param}"), value])
            .unwrap();
        assert_eq!(doc.execute(cmd).unwrap_err().code(), code);
    }
    let project = doc.project();
    assert_eq!(
        project.patch("mypad").unwrap().blocks()[0].value("key"),
        Some(json!(48))
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    project.save(&file).unwrap();
    assert_eq!(*project, Project::load(&file).unwrap());
}

#[test]
fn osc_unison_values_follow_the_catalog() {
    let mut doc = Document::new(Project::new("song"));
    for (name, args) in [
        ("patch new", &["unison-test"][..]),
        ("block add", &["unison-test", "osc"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let osc = &doc.project().patch("unison-test").unwrap().blocks()[0];
    assert_eq!(osc.value("unison"), Some(json!(1)));
    assert_eq!(osc.value("spread"), Some(json!(20.0)));
    for (param, value, valid) in [
        ("unison", "0", false),
        ("unison", "8", false),
        ("unison", "2.5", false),
        ("unison", "7", true),
        ("spread", "-1", false),
        ("spread", "40.5", true),
    ] {
        let path = format!("osc1.{param}");
        let cmd = Command::parse_text("block set", &["unison-test", &path, value]).unwrap();
        assert_eq!(doc.execute(cmd).is_ok(), valid, "{path} {value}");
    }
}

#[test]
fn defaults_and_names_are_valid() {
    let kinds = block_catalog()
        .iter()
        .map(|spec| spec.kind)
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            BlockKind::Osc,
            BlockKind::Noise,
            BlockKind::Filter,
            BlockKind::Env,
            BlockKind::Lfo,
            BlockKind::Amp,
            BlockKind::Drive,
            BlockKind::Delay,
            BlockKind::Reverb,
            BlockKind::Sampler,
            BlockKind::Chorus,
            BlockKind::Eq,
            BlockKind::Compressor,
        ]
    );
    assert_eq!(
        block_catalog()
            .iter()
            .filter(|spec| spec.scope == "track")
            .count(),
        4
    );
    for spec in block_catalog() {
        let mut names = BTreeSet::new();
        for param in spec.params {
            assert!(names.insert(param.name));
            match param.ty {
                BlockParamType::Float { default, min, max } => {
                    assert!((min..=max).contains(&default));
                }
                BlockParamType::Integer { default, min, max } => {
                    assert!((min..=max).contains(&default));
                }
                BlockParamType::Choice { default, values } => assert!(values.contains(&default)),
                BlockParamType::Sample { default } => assert_eq!(default, ""),
                BlockParamType::Modulation => assert!(param.modulation.is_some()),
            }
        }
        assert_eq!(
            spec.inputs.iter().collect::<BTreeSet<_>>().len(),
            spec.inputs.len()
        );
        assert_eq!(spec.outputs, ["out"]);
    }
}
