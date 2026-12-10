//! The instrument picker and the CLI browse the same sound catalog.
#![forbid(unsafe_code)]

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Event, Key, Modifiers, Role};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use ff_core::{CatalogFilter, CatalogOrigin, Command, Project};
use ff_engine::SessionHandle;
use home::in_temporary_home;
use patch::{execute, frame, press, session};

fn assert_order(
    ui: &Harness<'_>,
    handle: &SessionHandle,
    filter: CatalogFilter<'_>,
    flags: &[&str],
) {
    let cli = handle
        .execute(
            Command::parse_text("patch list", flags)
                .expect("valid flags")
                .into(),
        )
        .result
        .expect("the patch list query succeeds");
    let cli_ids: Vec<_> = cli["patches"]
        .as_array()
        .expect("the patch list is an array")
        .iter()
        .map(|row| {
            (
                row["id"].as_str().expect("every sound has an ID"),
                row["kind"].as_str().expect("every sound has a kind"),
            )
        })
        .collect();
    let project = handle.snapshot();
    let core_ids: Vec<_> = project
        .filter_catalog(filter)
        .map(|entry| entry.id.reference())
        .collect();
    assert_eq!(
        cli_ids.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
        core_ids
    );

    let mut rows: Vec<_> = ui
        .query_all(By::new().role(Role::Button))
        .filter_map(|node| {
            let label = node.accesskit_node().label()?;
            let fields: Vec<_> = label
                .trim_start_matches(['>', '*', ' '])
                .split_whitespace()
                .collect();
            let [
                name,
                origin @ ("factory" | "project"),
                kind @ ("patch" | "kit"),
                _category,
            ] = fields.as_slice()
            else {
                return None;
            };
            let id = if *origin == "factory" {
                format!("factory:{name}")
            } else {
                (*name).to_owned()
            };
            Some((node.rect().top(), id, (*kind).to_owned()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(rows.len(), cli_ids.len());
    for ((_, shown, kind), (id, expected_kind)) in rows.iter().zip(cli_ids) {
        assert_eq!(*kind, expected_kind, "{id}");
        assert!(
            shown == id
                || shown
                    .strip_suffix('…')
                    .is_some_and(|prefix| id.starts_with(prefix)),
            "row {shown:?} does not match {id:?}"
        );
    }
}

home::test_in_temporary_home!(kit_catalog_category_buttons_and_arrows_show_the_cli_order {
    let handle = session();
    execute(&handle, "patch new", &["z-pad", "--from", "factory:pad"]);
    execute(&handle, "patch new", &["a-pad"]);
    execute(&handle, "kit new", &["project-kit"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("All");
    assert_order(&ui, &handle, CatalogFilter::default(), &[]);

    press(&mut ui, Key::ArrowRight);
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("basic"),
            ..CatalogFilter::default()
        },
        &["--category", "basic"],
    );
    ui.get_by_label("pad").click();
    ui.run();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("pad"),
            ..CatalogFilter::default()
        },
        &["--category", "pad"],
    );
    ui.get_by_label_contains("> * pad");
    ui.get_by_label_contains("z-pad");
    ui.get_by_label("drums").click();
    ui.run();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("drums"),
            ..CatalogFilter::default()
        },
        &["--category", "drums"],
    );
    press(&mut ui, Key::Slash);
    ui.event(Event::Paste("PaDs percussion".into()));
    ui.step();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("drums"),
            search: Some("PaDs percussion"),
            ..CatalogFilter::default()
        },
        &["--category", "drums", "--search", "PaDs percussion"],
    );
    press(&mut ui, Key::Escape);
    ui.get_by_label("Project").click();
    ui.run();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            origin: Some(CatalogOrigin::Project),
            ..CatalogFilter::default()
        },
        &["--origin", "project"],
    );
    ui.get_by_label("All").click();
    ui.run();
    assert_order(&ui, &handle, CatalogFilter::default(), &[]);
    ui.get_by_label_contains(">   project-kit");
});

home::test_in_temporary_home!(picker_deletes_only_unused_project_sounds_after_confirmation {
    let handle = session();
    execute(&handle, "track rename", &["t1", "Lead"]);
    execute(&handle, "patch new", &["used", "--from", "init"]);
    execute(&handle, "patch new", &["unused"]);
    execute(&handle, "track patch", &["t1", "used"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Project").click();
    ui.run();
    press(&mut ui, Key::Delete);
    press(&mut ui, Key::Y);
    ui.get_by_label_contains("used by t1 (Lead)");
    press(&mut ui, Key::End);
    press(&mut ui, Key::Delete);
    ui.get_by_label_contains("Delete unused");
    press(&mut ui, Key::Escape);
    assert!(handle.snapshot().patch("unused").is_ok());
    press(&mut ui, Key::Backspace);
    press(&mut ui, Key::Y);
    assert!(handle.snapshot().patch("unused").is_err());
    assert!(ui.query_by_label_contains("unused  project").is_none());
});

#[test]
fn picker_deletes_a_library_sound_without_reopening() {
    in_temporary_home("picker_deletes_a_library_sound_without_reopening", || {
        let handle = session();
        execute(&handle, "patch export", &["init"]);
        let revision = handle.status().revision;
        let mut ui = frame(&handle);
        press(&mut ui, Key::B);
        ui.get_by_label("Library").click();
        ui.run();
        press(&mut ui, Key::Delete);
        assert!(sounds_folder().join("init.json").exists());
        press(&mut ui, Key::Y);
        assert!(!sounds_folder().join("init.json").exists());
        assert_eq!(handle.status().revision, revision);
        assert!(ui.query_by_label("Library").is_none());
        ui.get_by_label_contains("> * init");
        press(&mut ui, Key::Delete);
        ui.get_by_label_contains("Cannot delete factory sound factory:init");
    });
}

fn sounds_folder() -> std::path::PathBuf {
    std::env::home_dir()
        .expect("the child has a home")
        .join("Music/Fast Forward/Sounds")
}

#[test]
fn save_to_library_exports_a_factory_patch_and_picker_sees_it() {
    in_temporary_home(
        "save_to_library_exports_a_factory_patch_and_picker_sees_it",
        || {
            let handle = session();
            let revision = handle.status().revision;
            let mut ui = frame(&handle);
            press(&mut ui, Key::B);
            assert!(ui.query_by_label("Library").is_none());
            press(&mut ui, Key::Escape);
            press(&mut ui, Key::I);
            ui.get_by_label("Save to library").click();
            ui.run();
            ui.get_by_label("Saved init to the library.");
            assert!(sounds_folder().join("init.json").is_file());
            assert_eq!(handle.status().revision, revision);

            press(&mut ui, Key::B);
            ui.get_by_label("Library").click();
            ui.run();
            ui.get_by_label_contains("init  library  patch");
        },
    );
}

#[test]
fn save_to_library_exports_a_kit_with_its_pads_and_project_patches() {
    in_temporary_home(
        "save_to_library_exports_a_kit_with_its_pads_and_project_patches",
        || {
            let handle = session();
            execute(&handle, "patch new", &["my-hit", "--from", "kick"]);
            execute(&handle, "kit new", &["room"]);
            execute(&handle, "kit pad set", &["room", "36", "my-hit"]);
            execute(&handle, "track patch", &["t1", "room"]);
            let mut ui = frame(&handle);
            press(&mut ui, Key::I);
            ui.get_by_label("Save to library").click();
            ui.run();
            ui.get_by_label("Saved room to the library.");

            let (name, exported) =
                Project::load_sound_file(&sounds_folder().join("room.json")).unwrap();
            assert_eq!(name, "room");
            let (kit, _) = exported.resolve_kit("room").unwrap();
            assert_eq!(kit.pads()[0].note.midi(), 36);
            assert_eq!(kit.pads()[0].patch, "my-hit");
            assert_eq!(
                exported.patch("my-hit").unwrap(),
                handle.snapshot().patch("my-hit").unwrap()
            );
        },
    );
}

home::test_in_temporary_home!(save_to_library_confirms_before_replacing_a_patch {
    let handle = session();
    execute(&handle, "patch new", &["my-hit", "--from", "kick"]);
    execute(&handle, "track patch", &["t1", "my-hit"]);
    execute(&handle, "patch export", &["my-hit"]);
    let file = sounds_folder().join("my-hit.json");
    let original = std::fs::read(&file).unwrap();
    execute(&handle, "block add", &["my-hit", "osc", "--id", "extra"]);
    let revision = handle.status().revision;
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    ui.get_by_label("Save to library").click();
    ui.run();
    ui.get_by_label("Replace library my-hit?");
    assert_eq!(std::fs::read(&file).unwrap(), original);
    press(&mut ui, Key::Escape);
    assert!(ui.query_by_label("Replace library my-hit?").is_none());
    assert_eq!(std::fs::read(&file).unwrap(), original);

    ui.get_by_label("Save to library").click();
    ui.run();
    press(&mut ui, Key::Y);
    ui.get_by_label("Saved my-hit to the library.");
    let (_, saved) = Project::load_sound_file(&file).unwrap();
    assert_eq!(saved.patch("my-hit").unwrap(), handle.snapshot().patch("my-hit").unwrap());
    assert_eq!(handle.status().revision, revision);
});

home::test_in_temporary_home!(save_to_library_offers_only_rename_for_an_unreadable_file {
    let handle = session();
    let folder = sounds_folder();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("init.json"), "{broken").unwrap();
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    ui.get_by_label("Save to library").click();
    ui.run();
    ui.get_by_label_contains("already exists. New name:");
    assert!(ui.query_by_label("Replace library init?").is_none());
});

#[test]
fn save_to_library_shortcut_prompts_for_a_new_name_on_conflict() {
    in_temporary_home(
        "save_to_library_shortcut_prompts_for_a_new_name_on_conflict",
        || {
            let handle = session();
            execute(&handle, "track patch", &["t1", "factory:drums"]);
            execute(&handle, "kit export", &["factory:drums"]);
            let folder = sounds_folder();
            let existing = folder.join("drums.json");
            let original = std::fs::read(&existing).unwrap();
            let mut ui = frame(&handle);
            press(&mut ui, Key::I);
            press(&mut ui, Key::Tab);
            press(&mut ui, Key::Tab);
            ui.key_press_modifiers(Modifiers::ALT, Key::S);
            ui.step();
            ui.get_by_label("Replace library drums?");
            ui.get_by_label("Rename").click();
            ui.run();
            ui.get_by_label_contains("already exists. New name:");
            ui.event(Event::Text("room-drums".into()));
            press(&mut ui, Key::Enter);
            ui.run();
            ui.get_by_label("Saved room-drums to the library.");
            assert_eq!(std::fs::read(existing).unwrap(), original);
            let (name, project) =
                Project::load_sound_file(&folder.join("room-drums.json")).unwrap();
            assert_eq!(name, "room-drums");
            let snapshot = handle.snapshot();
            let (source, _) = snapshot.resolve_kit("factory:drums").unwrap();
            assert_eq!(
                project.resolve_kit(&name).unwrap().0.pads().len(),
                source.pads().len()
            );
        },
    );
}

#[test]
fn picking_library_sounds_previews_and_assigns_project_copies() {
    in_temporary_home(
        "picking_library_sounds_previews_and_assigns_project_copies",
        || {
            let maker = session();
            execute(&maker, "patch new", &["bright"]);
            execute(&maker, "patch export", &["bright"]);
            execute(&maker, "patch new", &["z-hit"]);
            execute(&maker, "patch export", &["z-hit"]);
            execute(&maker, "kit new", &["room"]);
            execute(&maker, "kit pad set", &["room", "36", "factory:kick"]);
            execute(&maker, "kit export", &["room"]);
            let home = std::env::home_dir().expect("the child has a home");
            for file in ["broken.json", "incomplete.json"] {
                std::fs::write(home.join("Music/Fast Forward/Sounds").join(file), "{")
                    .expect("write an invalid library file");
            }

            let handle = session();
            let mut ui = frame(&handle);
            let revision = handle.status().revision;
            press(&mut ui, Key::B);
            ui.get_by_label("Library").click();
            ui.run();
            ui.get_by_label_contains("bright  library  patch");
            ui.get_by_label_contains("library  kit");
            press(&mut ui, Key::Home);
            press(&mut ui, Key::Space);
            ui.get_by_label_contains("Playing library:bright");
            ui.get_by_label("Library warnings: 2");
            assert_eq!(handle.status().revision, revision);
            assert!(handle.snapshot().patch("bright").is_err());
            press(&mut ui, Key::Enter);
            let project = handle.snapshot();
            assert_eq!(project.tracks()[0].patch(), Some("bright"));
            assert!(project.patch("bright").is_ok());

            press(&mut ui, Key::I);
            ui.get_by_label("Assign kit").click();
            ui.run();
            assert!(ui.query_by_label_contains("bright (library)").is_none());
            press(&mut ui, Key::End);
            press(&mut ui, Key::Space);
            ui.get_by_label("Playing library:room.");
            assert!(handle.snapshot().resolve_kit("room").is_err());
            ui.get_by_label_contains("room (library)").click();
            ui.run();
            assert_eq!(handle.snapshot().tracks()[0].patch(), Some("room"));

            press(&mut ui, Key::Insert);
            ui.event(Event::Text("38".into()));
            press(&mut ui, Key::Enter);
            ui.run();
            ui.get_by_label_contains("Target patch for MIDI 38");
            assert!(ui.query_by_label_contains("room (library)").is_none());
            press(&mut ui, Key::End);
            ui.get_by_label_contains("z-hit (library)").click();
            ui.run();
            let project = handle.snapshot();
            let (kit, _) = project.resolve_kit("room").unwrap();
            assert!(project.patch("z-hit").is_ok());
            assert!(
                kit.pads()
                    .iter()
                    .any(|pad| pad.note.midi() == 38 && pad.patch == "z-hit")
            );
        },
    );
}
