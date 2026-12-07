//! The ordered catalog is the common source of sound identities and graphs.
#![forbid(unsafe_code)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    ptr,
};

use ff_core::{
    BlockKind, CatalogEntry, CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, CatalogPayload,
    Command, Document, Kit, Patch, PreviewNote, PreviewPolicy, Project, Ticks, factory_patches,
    init_patch,
};

#[path = "fixtures/factory_voices.rs"]
mod factory_voices;

use factory_voices::{Voice, voices};

fn factory_id(name: &str) -> CatalogId<'_> {
    CatalogId {
        origin: CatalogOrigin::Factory,
        name,
    }
}

fn listed<'a>(view: &[CatalogEntry<'a>], id: CatalogId<'_>) -> CatalogEntry<'a> {
    let mut matching = view.iter().copied().filter(|entry| entry.id == id);
    let entry = matching.next().expect("the expected ID is listed");
    assert!(matching.next().is_none(), "duplicate ID: {id:?}");
    entry
}

#[test]
fn factory_catalog_contains_only_the_basic_sounds() {
    let project = Project::new("Factory sounds");
    let mut sounds: Vec<_> = project
        .catalog()
        .map(|entry| (entry.id.name, entry.kind(), entry.category))
        .collect();
    sounds.sort_unstable_by_key(|sound| sound.0);
    use CatalogKind::{Kit, Patch};
    assert_eq!(
        sounds,
        [
            ("bass", Patch, Some("bass")),
            ("clap", Patch, Some("drums")),
            ("closed-hat", Patch, Some("drums")),
            ("drums", Kit, Some("drums")),
            ("init", Patch, Some("basic")),
            ("keys", Patch, Some("keys")),
            ("kick", Patch, Some("drums")),
            ("lead", Patch, Some("lead")),
            ("open-hat", Patch, Some("drums")),
            ("pad", Patch, Some("pad")),
            ("pluck", Patch, Some("pluck")),
            ("rim", Patch, Some("drums")),
            ("snare", Patch, Some("drums")),
            ("sub-bass", Patch, Some("bass")),
            ("tom", Patch, Some("drums")),
        ]
    );
}

fn check_expected_subset(view: &[CatalogEntry<'_>]) {
    let mut categories = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for Voice {
        name,
        category,
        family,
        pitch,
    } in voices()
    {
        assert!(ids.insert(name), "repeated expected name: {name}");
        let entry = listed(view, factory_id(name));
        let actual = entry.category.expect("factory voices have categories");
        assert_eq!(actual, category, "{name}");
        if category == "drum" {
            let preview = entry
                .preview
                .default_note()
                .expect("factory drum patches have a default preview note");
            assert_eq!(preview.pitch.midi(), pitch, "{name}");
        }
        *categories.entry(actual).or_insert(0) += 1;
        let patch = entry.patch().expect("the listed voice is a patch");
        assert_eq!(patch.name(), name);
        assert!(patch.reaches_output(), "{name} has no path to output");
        assert!(
            patch
                .blocks()
                .iter()
                .all(|block| block.kind() != BlockKind::Sampler),
            "{name} requires samples"
        );
        if let Some(family) = family {
            assert!(entry.tags.contains(&family), "{name} lacks family {family}");
        }
    }
    assert_eq!(
        categories,
        BTreeMap::from([
            ("basic", 1),
            ("bass", 10),
            ("lead", 10),
            ("keys", 10),
            ("pluck", 10),
            ("pad", 10),
            ("drum", 15),
        ])
    );
}

#[test]
fn expected_factory_voices_list_assign_and_reload_by_identity() {
    let mut doc = Document::new(Project::new("Factory voice references"));
    let project = doc.project();
    check_expected_subset(&project.catalog().collect::<Vec<_>>());
    for category in ["bass", "lead", "keys", "pluck", "pad", "drum"] {
        let families: BTreeSet<_> = voices()
            .filter(|voice| voice.category == category)
            .filter_map(|voice| voice.family)
            .collect();
        assert!(families.len() >= 3, "{category}: {families:?}");
    }
    for Voice {
        name,
        category,
        family,
        ..
    } in voices()
    {
        let id = factory_id(name);
        let mut matches = project.filter_catalog(CatalogFilter {
            category: Some(category),
            kind: Some(CatalogKind::Patch),
            origin: Some(CatalogOrigin::Factory),
            search: family,
        });
        assert!(matches.any(|entry| entry.id == id), "{id:?} not in filter");

        let (patch, resolved, _) = project.resolve_patch(&id.reference()).unwrap();
        assert_eq!(resolved, id);
        assert!(ptr::eq(
            patch,
            project.catalog_entry(id).unwrap().patch().unwrap()
        ));
    }
    for Voice { name, .. } in voices() {
        doc.execute(Command::TrackAdd {
            name: None,
            patch: Some(factory_id(name).reference().into_owned()),
            audio: false,
        })
        .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("references.ffp");
    doc.project().save(&path).unwrap();
    let reopened = Project::load(&path).unwrap();
    assert_eq!(reopened.patches(), []);
    assert_eq!(reopened.tracks().len(), voices().count());
    for (track, Voice { name, .. }) in reopened.tracks().iter().zip(voices()) {
        assert_eq!(track.patch(), factory_id(name).reference());
        assert_eq!(reopened.patch(track.patch()).unwrap().name(), name);
    }
}

#[test]
fn provenance_names_each_expected_factory_voice_once() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../patches/PROVENANCE.md");
    let provenance =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut names = BTreeMap::new();
    for (name, details) in provenance
        .lines()
        .filter_map(|line| line.strip_prefix("| `")?.split_once("` |"))
    {
        assert!(
            !details.trim_matches([' ', '|']).is_empty(),
            "{name} has no design note"
        );
        *names.entry(name).or_insert(0) += 1;
    }
    for Voice { name, .. } in voices() {
        assert_eq!(names.get(name), Some(&1), "design notes for factory:{name}");
    }
}

#[test]
fn an_extra_factory_voice_does_not_change_the_expected_subset() {
    let project = Project::new("Extended catalog");
    let mut graph = serde_json::to_value(init_patch()).unwrap();
    graph["name"] = "extra-voice".into();
    let graph: Patch = serde_json::from_value(graph).unwrap();
    let extra = CatalogEntry {
        id: factory_id(graph.name()),
        category: Some("drum"),
        tags: &["percussion"],
        preview: PreviewPolicy::Melodic,
        payload: CatalogPayload::Patch(&graph),
    };
    let view = std::iter::once(extra)
        .chain(project.catalog())
        .collect::<Vec<_>>();
    check_expected_subset(&view);
    assert!(ptr::eq(
        listed(&view, extra.id).patch().unwrap(),
        ptr::from_ref(&graph)
    ));
}

#[test]
fn kit_catalog_uses_the_eight_original_definitions() {
    let definitions = [
        include_str!("../../../patches/rack-studio.json"),
        include_str!("../../../patches/rack-boom.json"),
        include_str!("../../../patches/rack-chip.json"),
        include_str!("../../../patches/rack-velvet.json"),
        include_str!("../../../patches/rack-punch.json"),
        include_str!("../../../patches/rack-dust.json"),
        include_str!("../../../patches/rack-metal.json"),
        include_str!("../../../patches/rack-glass.json"),
    ];
    let project = Project::new("factory kits");
    let entries: Vec<_> = project
        .filter_catalog(CatalogFilter {
            kind: Some(CatalogKind::Kit),
            ..CatalogFilter::default()
        })
        .collect();
    for (definition, entry) in definitions.into_iter().zip(&entries) {
        let expected: Kit = serde_json::from_str(definition).unwrap();
        assert_eq!(entry.id, factory_id(expected.name()));
        assert_eq!(entry.category, Some("drum"));
        assert_eq!(entry.preview, PreviewPolicy::Kit);
        let (resolved, id) = project.resolve_kit(&entry.id.reference()).unwrap();
        assert_eq!(id, entry.id);
        let CatalogPayload::Kit(kit) = entry.payload else {
            panic!("kit row has no kit payload");
        };
        assert_eq!(kit, &expected);
        assert!(ptr::eq(kit, resolved));
        for pad in kit.pads() {
            assert_eq!(
                project.resolve_pad(id.origin, pad).unwrap().1.origin,
                id.origin
            );
        }
    }
    assert!(entries.len() >= definitions.len());
}

#[test]
fn factory_metadata_and_graphs_agree_in_legacy_order() {
    const LEGACY: [(&str, &str); 6] = [
        ("init", "basic"),
        ("warm-pad", "pad"),
        ("sub-bass", "bass"),
        ("pluck", "pluck"),
        ("lead", "lead"),
        ("keys", "keys"),
    ];
    let project = Project::new("factory");
    let mut identities = BTreeSet::new();
    let mut legacy = Vec::new();
    let mut graphs = Vec::new();
    for entry in project.catalog() {
        assert!(
            identities.insert(entry.id),
            "duplicate identity: {:?}",
            entry.id
        );
        assert_eq!(entry.id.origin, CatalogOrigin::Factory);
        let category = entry
            .category
            .filter(|category| !category.trim().is_empty())
            .unwrap();
        if let Some(patch) = entry.patch() {
            let preview = entry.preview.default_note().unwrap();
            assert!(preview.pitch.midi() <= 127);
            assert!((1..=127).contains(&preview.velocity));
            assert!(preview.length >= Ticks::ONE);
            assert_eq!(entry.kind(), CatalogKind::Patch);
            assert_eq!(entry.id.name, patch.name());
            assert!(ptr::eq(project.patch(entry.id.name).unwrap(), patch));
            graphs.push(patch);
        }
        if LEGACY.iter().any(|(name, _)| *name == entry.id.name) {
            assert_eq!(entry.kind(), CatalogKind::Patch);
            legacy.push((entry.id.name, category));
        }
    }
    assert_eq!(legacy, LEGACY);
    assert_eq!(graphs.len(), factory_patches().len());
    assert!(
        graphs
            .into_iter()
            .zip(factory_patches())
            .all(|(entry, patch)| ptr::eq(entry, patch))
    );
    assert!(ptr::eq(
        project
            .catalog_entry(CatalogId {
                origin: CatalogOrigin::Factory,
                name: "init"
            })
            .unwrap()
            .patch()
            .unwrap(),
        init_patch()
    ));
}

#[test]
fn filter_catalog_intersects_facets_and_searches_all_metadata_in_order() {
    let mut document = Document::new(Project::new("catalog"));
    document
        .execute(Command::PatchNew {
            name: "triangle-pad".into(),
            from: None,
        })
        .unwrap();
    let project = document.project();
    let matching = |filter| {
        project
            .filter_catalog(filter)
            .map(|entry| entry.id.name)
            .collect::<Vec<_>>()
    };
    let expected = ["warm-pad", "pluck", "keys", "triangle-pad"];
    let triangle_matches = matching(CatalogFilter {
        search: Some("  TrI  "),
        ..CatalogFilter::default()
    });
    assert_eq!(
        triangle_matches
            .into_iter()
            .filter(|name| expected.contains(name))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        matching(CatalogFilter {
            category: Some("pad"),
            kind: Some(CatalogKind::Patch),
            origin: Some(CatalogOrigin::Factory),
            search: Some(" WaRm\tPAD  Verb "),
        }),
        ["warm-pad"]
    );
    assert_eq!(
        matching(CatalogFilter {
            search: Some("basic saw"),
            ..CatalogFilter::default()
        }),
        ["init"]
    );
    for filter in [
        CatalogFilter {
            category: Some("pad"),
            origin: Some(CatalogOrigin::Project),
            search: Some("tri pad"),
            ..CatalogFilter::default()
        },
        CatalogFilter {
            kind: Some(CatalogKind::Kit),
            origin: Some(CatalogOrigin::Project),
            ..CatalogFilter::default()
        },
    ] {
        assert_eq!(matching(filter), Vec::<&str>::new(), "{filter:?}");
    }
    assert_eq!(
        matching(CatalogFilter {
            search: Some(" \t\n "),
            ..CatalogFilter::default()
        }),
        project
            .catalog()
            .map(|entry| entry.id.name)
            .collect::<Vec<_>>()
    );
}

#[test]
fn filter_search_case_folds_terms_for_ascii_metadata() {
    let project = Project::new("catalog");
    for (search, names) in [
        ("ſub-baß", &["sub-bass"][..]),
        (" ſUB-BAẞ\tſine ", &["sub-bass"]),
        ("\u{212a}eys sine triangle delay", &["keys"]),
        ("ınıt", &[]),
    ] {
        let matches = project
            .filter_catalog(CatalogFilter {
                search: Some(search),
                ..CatalogFilter::default()
            })
            .map(|entry| entry.id.name)
            .collect::<Vec<_>>();
        assert_eq!(matches, names, "{search:?}");
    }
}

#[test]
fn filter_preview_fills_only_omitted_note_options() {
    let policy = PreviewPolicy::Melodic;
    let defaults = PreviewNote {
        pitch: "C4".parse().unwrap(),
        velocity: 100,
        length: Ticks::try_from(1.0).unwrap(),
    };
    assert_eq!(policy.note(None, None, None), Some(defaults));
    assert_eq!(PreviewPolicy::Kit.default_note(), None);
    let pitch = "0".parse().unwrap();
    assert_eq!(
        policy.note(Some(pitch), None, Some(Ticks::ONE)),
        Some(PreviewNote {
            pitch,
            length: Ticks::ONE,
            ..defaults
        })
    );
    assert_eq!(
        policy.note(None, Some(1), None),
        Some(PreviewNote {
            velocity: 1,
            ..defaults
        })
    );
}

#[test]
fn project_patches_follow_the_factory_in_creation_order() {
    let mut document = Document::new(Project::new("with-patches"));
    for name in ["z-pad", "a-pad"] {
        document
            .execute(Command::PatchNew {
                name: name.into(),
                from: None,
            })
            .unwrap();
    }
    let project = document.project();
    let mut entries = project.catalog();
    let factory = Project::new("factory only");
    for entry in factory.catalog() {
        assert_eq!(entry.id.origin, CatalogOrigin::Factory);
        assert_eq!(entries.next().unwrap().id, entry.id);
    }
    let project_entries = entries.collect::<Vec<_>>();
    assert_eq!(
        project_entries
            .iter()
            .map(|entry| entry.id.name)
            .collect::<Vec<_>>(),
        ["z-pad", "a-pad"]
    );
    for entry in project_entries {
        assert_eq!(entry.id.origin, CatalogOrigin::Project);
        assert_eq!(entry.kind(), CatalogKind::Patch);
        assert_eq!(entry.category, None);
        assert_eq!(entry.preview, PreviewPolicy::Melodic);
        assert!(ptr::eq(
            project.patch(entry.id.name).unwrap(),
            entry.patch().unwrap()
        ));
        assert!(project.catalog_entry(entry.id).is_some());
        assert!(
            project
                .catalog_entry(CatalogId {
                    origin: CatalogOrigin::Factory,
                    name: entry.id.name
                })
                .is_none()
        );
    }
}
