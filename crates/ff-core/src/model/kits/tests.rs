use serde_json::json;

use super::{Kit, validate_factory_kits};
use crate::{CatalogOrigin, CatalogPayload, Command, Document, Project, init_patch};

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
    let check = |project: &Project| {
        let sound = |index: usize| {
            project
                .resolve_sound(project.tracks()[index].patch())
                .expect("valid track")
        };
        assert!(sound(0).patch().unwrap().blocks().is_empty());
        assert_eq!(sound(0).id.origin, CatalogOrigin::Project);
        let CatalogPayload::Kit(factory) = sound(1).payload else {
            panic!("expected factory kit")
        };
        assert_eq!(sound(1).id.origin, CatalogOrigin::Factory);
        // The embedded pad uses a bare name, but cannot see the project kit named init.
        assert_eq!(
            project
                .pad_patch(sound(1).id.origin, &factory.pads()[0])
                .expect("factory pad"),
            init_patch()
        );
        assert!(matches!(sound(2).payload, CatalogPayload::Kit(kit) if kit.pads().is_empty()));
        assert_eq!(sound(2).id.origin, CatalogOrigin::Project);
        assert_eq!(sound(3).patch(), Some(init_patch()));
        assert_eq!(sound(3).id.origin, CatalogOrigin::Factory);
    };
    check(&project);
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
    assert!(project.rename_kit("init", "stub-rack".into()).is_err());
    project.rename_kit("init", "renamed-kit".into()).unwrap();
    check(&project);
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
            .map(|t| t.patch())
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
    check(&reopened);
    let mut doc = Document::new(reopened);
    doc.execute(Command::TrackPatch {
        track: "t3".into(),
        patch: "factory:init".into(),
    })
    .unwrap();
    let mut project = doc.project().clone();
    project.remove_kit("renamed-kit").unwrap();
    assert_eq!(project.kits(), []);
    assert_eq!(project.tracks()[3].patch(), "factory:init");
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
