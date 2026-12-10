//! Komplete Kontrol pages and detents for built-in patches.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use ff_core::{Command, Document, Project, factory_patches};
use ff_engine::KnobMap;
use serde_json::json;

#[test]
fn first_page_uses_curated_slots_and_fills_the_missing_lfo_slot() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::PatchNew {
        name: "local".into(),
        from: Some("factory:init".into()),
    })
    .unwrap();
    let curated = [
        "filter1.cutoff",
        "filter1.resonance",
        "env1.attack",
        "env1.decay",
        "env1.sustain",
        "env1.release",
        "osc1.wave",
        "amp1.gain",
    ];
    let init = KnobMap::new(doc.project().patch("factory:init").unwrap());
    assert_eq!(
        init.page(0)
            .iter()
            .map(|knob| knob.parameter())
            .collect::<Vec<_>>(),
        curated
    );
    assert_eq!(init.page(1)[0].parameter(), "osc1.octave");

    doc.execute(Command::parse_text("block add", &["local", "lfo"]).unwrap())
        .unwrap();
    let map = KnobMap::new(doc.project().patch("local").unwrap());
    let mut curated = curated;
    curated[6] = "lfo1.rate";
    assert_eq!(
        map.page(0)
            .iter()
            .map(|knob| knob.parameter())
            .collect::<Vec<_>>(),
        curated
    );
    assert_eq!(map.page(1)[0].parameter(), "osc1.wave");
}

#[test]
fn factory_pages_expose_each_eligible_parameter_once_with_short_unique_labels() {
    use ff_core::BlockParamType::{Choice, Float, Integer};

    for patch in factory_patches() {
        let map = KnobMap::new(patch);
        let mut labels = BTreeSet::new();
        let mut addresses = BTreeSet::new();
        for page in 0..map.pages() {
            assert!(map.page(page).len() <= 8);
            for knob in map.page(page) {
                let label = knob.label().name;
                assert!(label.len() <= 8, "{}: {label}", patch.name());
                assert!(labels.insert(label.clone()), "{}: {label}", patch.name());
                assert!(addresses.insert(knob.parameter().to_owned()));
            }
        }
        let expected = patch.blocks().iter().flat_map(|block| {
            block.kind().spec().params.iter().filter_map(|param| {
                matches!(param.ty, Float { .. } | Integer { .. } | Choice { .. })
                    .then(|| format!("{}.{}", block.id(), param.name))
            })
        });
        assert_eq!(addresses, expected.collect());
    }
}

#[test]
fn detents_start_at_the_current_value_and_clamp_without_wrapping() {
    let mut doc = Document::new(Project::new("song"));
    for (command, args) in [
        ("patch new", &["local", "--from", "factory:init"][..]),
        ("block set", &["local", "filter1.cutoff", "2000"]),
        ("block set", &["local", "osc1.wave", "square"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let map = KnobMap::new(doc.project().patch("local").unwrap());
    let cutoff = &map.page(0)[0];
    let expected = 2000.0 * 1000.0_f64.powf(0.03);
    assert!((cutoff.stepped(3).unwrap().as_f64().unwrap() - expected).abs() < 1e-9);
    assert_eq!(cutoff.stepped(300), Some(json!(20_000.0)));
    let label = cutoff.label();
    assert_eq!(label.value, "2.0k");
    assert!((label.fraction.unwrap() - 2.0 / 3.0).abs() < 1e-6);
    assert_eq!(map.page(0)[3].label().value, "100ms");
    assert_eq!(map.page(0)[4].label().value, "0.70");
    let wave = &map.page(0)[6];
    assert_eq!(wave.stepped(1), Some(json!("triangle")));
    assert_eq!(wave.stepped(9), Some(json!("triangle")));
    assert_eq!(wave.stepped(-9), Some(json!("saw")));
    let octave = &map.page(1)[0];
    assert_eq!(octave.label().value, "0");
    assert_eq!(octave.stepped(-2), Some(json!(-2)));
}
