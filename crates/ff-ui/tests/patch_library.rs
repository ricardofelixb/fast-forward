//! The instrument picker and the CLI browse the same sound catalog.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Event, Key, Role};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use ff_core::{CatalogFilter, CatalogOrigin, Command};
use ff_engine::SessionHandle;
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

#[test]
fn kit_catalog_category_buttons_and_arrows_show_the_cli_order() {
    let handle = session();
    execute(&handle, "patch new", &["z-pad"]);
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
}

const LIBRARY_CHILD: &str = "FF_UI_LIBRARY_TEST_CHILD";

/// Runs `test` in a child test process whose personal library lives in a temporary home.
fn in_temporary_home(test: &str, run: impl FnOnce()) {
    if std::env::var_os(LIBRARY_CHILD).is_some() {
        run();
        return;
    }
    let home = tempfile::tempdir().expect("create a temporary home");
    let status = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args(["--exact", test, "--nocapture"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env(LIBRARY_CHILD, "1")
        .status()
        .expect("run the test in a temporary home");
    assert!(status.success(), "{test} failed in a temporary home");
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
            ui.get_by_label_contains("room  library  kit");
            press(&mut ui, Key::Home);
            press(&mut ui, Key::Space);
            ui.get_by_label_contains("Playing library:bright");
            ui.get_by_label("Library warnings: 2");
            assert_eq!(handle.status().revision, revision);
            assert!(handle.snapshot().patch("bright").is_err());
            press(&mut ui, Key::Enter);
            let project = handle.snapshot();
            assert_eq!(project.tracks()[0].patch(), "bright");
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
            assert_eq!(handle.snapshot().tracks()[0].patch(), "room");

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
