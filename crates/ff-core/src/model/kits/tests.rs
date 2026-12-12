use std::collections::BTreeSet;

use serde_json::json;

use super::{Kit, validate_factory_kits};
use crate::{
    CatalogKind, CatalogOrigin, CatalogPayload, Command, Document, PreviewPolicy, Project,
    init_patch,
};

#[test]
fn mixed_kind_shadows_keep_bare_and_qualified_assignments_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shadow.ffp");
    let mut doc = Document::new(Project::new("shadow"));
    for _ in 0..4 {
        doc.execute(Command::TrackAdd {
            name: None,
            patch: None,
            audio: false,
            position: None,
        })
        .unwrap();
    }
    doc.project().save(&path).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    data["patches"] = json!([{ "name": "stub-rack", "blocks": [], "cables": [] }]);
    data["kits"] = json!([{ "name": "init", "pads": [] }]);
    for (track, reference) in ["stub-rack", "factory:stub-rack", "init", "factory:init"]
        .into_iter()
        .enumerate()
    {
        data["tracks"][track]["patch"] = json!(reference);
    }
    std::fs::write(&path, data.to_string()).unwrap();
    let mut project = Project::load(&path).unwrap();
    check_shadows(&project);
    assert!(
        project
            .patch("init")
            .unwrap_err()
            .message()
            .contains("not a patch")
    );
    assert!(
        project
            .remove_kit("init")
            .unwrap_err()
            .message()
            .contains("t3")
    );
    let mut copy = Document::new(project.clone());
    let error = copy
        .execute(Command::parse_text("kit remove", &["factory:stub-rack"]).unwrap())
        .unwrap_err();
    assert!(error.message().contains("fast-forward kit new"));
    assert!(error.message().contains("--from factory:stub-rack"));
    assert_eq!(copy.project(), &project);
    copy.execute(Command::parse_text("kit new", &["copy", "--from", "factory:stub-rack"]).unwrap())
        .unwrap();
    let pad = &copy.project().kits()[1].pads()[0];
    assert_eq!(pad.patch, "factory:init");
    assert_eq!(
        copy.project()
            .pad_patch(CatalogOrigin::Project, pad)
            .unwrap(),
        init_patch()
    );
    assert!(project.rename_kit("init", "stub-rack".into()).is_err());
    project.rename_kit("init", "renamed-kit".into()).unwrap();
    check_shadows(&project);
    let mut doc = Document::new(project);
    for (name, args) in [
        ("patch new", &["copy", "--from", "stub-rack"][..]),
        ("patch rename", &["stub-rack", "renamed-patch"]),
    ] {
        doc.execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    assert_eq!(doc.project().patch("copy").unwrap().blocks(), []);
    assert_eq!(
        doc.project()
            .tracks()
            .iter()
            .map(|t| t.patch().expect("native fixture"))
            .collect::<Vec<_>>(),
        [
            "renamed-patch",
            "factory:stub-rack",
            "renamed-kit",
            "factory:init"
        ]
    );
    doc.project().save(&path).unwrap();
    let reopened = Project::load(&path).unwrap();
    assert_eq!(&reopened, doc.project());
    check_shadows(&reopened);
    let mut doc = Document::new(reopened);
    doc.execute(Command::TrackPatch {
        track: "t3".into(),
        patch: "factory:init".into(),
    })
    .unwrap();
    let mut project = doc.project().clone();
    project.remove_kit("renamed-kit").unwrap();
    assert_eq!(project.kits(), []);
    assert_eq!(project.tracks()[3].patch(), Some("factory:init"));
}

fn check_shadows(project: &Project) {
    let sound = |index: usize| {
        project
            .track_sound(&project.tracks()[index])
            .expect("valid track reference")
    };
    assert_eq!(sound(0).patch().expect("project graph").blocks(), []);
    assert_eq!(sound(0).id.origin, CatalogOrigin::Project);
    let factory = sound(1);
    let CatalogPayload::Kit(kit) = factory.payload else {
        panic!("expected factory kit")
    };
    assert_eq!(factory.id.origin, CatalogOrigin::Factory);
    assert_eq!(factory.id.reference(), "factory:stub-rack");
    assert_eq!(factory.display_name(), "stub-rack");
    assert_eq!(factory.kind(), CatalogKind::Kit);
    assert_eq!(factory.category, Some("drums"));
    let no_tags: &[&str] = &[];
    assert_ne!(factory.tags, no_tags);
    assert_eq!(factory.preview, PreviewPolicy::Kit);
    assert_eq!(sound(2).preview, PreviewPolicy::Kit);
    assert_eq!(sound(3).preview, PreviewPolicy::Melodic);
    assert_eq!(
        project
            .catalog()
            .map(|entry| entry.id)
            .collect::<BTreeSet<_>>()
            .len(),
        project.catalog().count()
    );
    // The embedded pad uses a bare name, but cannot see the project kit named init.
    assert_eq!(
        project
            .pad_patch(factory.id.origin, &kit.pads()[0])
            .expect("factory pad"),
        init_patch()
    );
    assert!(matches!(sound(2).payload, CatalogPayload::Kit(kit) if kit.pads().is_empty()));
    assert_eq!(sound(2).id.origin, CatalogOrigin::Project);
    assert_eq!(sound(3).patch(), Some(init_patch()));
    assert_eq!(sound(3).id.origin, CatalogOrigin::Factory);
}

#[test]
fn factory_kit_copy_keeps_its_pad_target_after_a_project_shadow_appears() {
    let mut doc = Document::new(Project::new("copy"));
    doc.execute(Command::parse_text("kit new", &["copy", "--from", "factory:stub-rack"]).unwrap())
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.ffp");
    doc.project().save(&file).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    data["patches"] = json!([{"name":"init","blocks":[],"cables":[]}]);
    std::fs::write(&file, data.to_string()).unwrap();

    let reopened = Project::load(&file).unwrap();
    let pad = &reopened.kits()[0].pads()[0];
    let (_, target) = reopened.resolve_pad(CatalogOrigin::Project, pad).unwrap();
    assert_eq!(target.origin, CatalogOrigin::Factory, "saved pad: {pad:?}");
    assert_eq!(pad.patch, "factory:init");
}

#[test]
fn factory_kit_targets_must_be_graphs_in_the_factory() {
    for (name, patch, error) in [
        ("rack", "project-only", "unknown factory patch"),
        ("rack", "factory:rack", "not a patch"),
        ("init", "init", "duplicate sound name"),
    ] {
        let kit: Kit = serde_json::from_value(json!({
            "name": name,
            "pads": [{"note": 36, "label": "Kick", "patch": patch, "pitch": 60}]
        }))
        .unwrap();
        assert!(
            validate_factory_kits(&[kit])
                .unwrap_err()
                .message()
                .contains(error)
        );
    }
}
