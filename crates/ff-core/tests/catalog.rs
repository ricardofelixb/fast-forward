//! The ordered catalog is the common source of sound identities and graphs.
#![forbid(unsafe_code)]

use std::{collections::BTreeSet, ptr};

use ff_core::{
    CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, Command, Document, PreviewNote,
    PreviewPolicy, Project, Ticks, factory_patches, init_patch,
};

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
    assert_eq!(
        matching(CatalogFilter {
            search: Some("  TrI  "),
            ..CatalogFilter::default()
        }),
        ["warm-pad", "pluck", "keys", "triangle-pad"]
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
        ("baß", &["sub-bass"][..]),
        (" BAẞ\tſine ", &["sub-bass"]),
        ("\u{212a}eys", &["keys"]),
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
    assert!(
        entries
            .by_ref()
            .take(factory_patches().len())
            .all(|entry| entry.id.origin == CatalogOrigin::Factory)
    );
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
