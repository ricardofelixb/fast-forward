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
    execute(&handle, "track patch", &["t1", "warm-pad"]);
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
    ui.get_by_label_contains("> * warm-pad");
    ui.get_by_label("drum").click();
    ui.run();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("drum"),
            ..CatalogFilter::default()
        },
        &["--category", "drum"],
    );
    press(&mut ui, Key::Slash);
    ui.event(Event::Paste("PaDs percussion".into()));
    ui.step();
    assert_order(
        &ui,
        &handle,
        CatalogFilter {
            category: Some("drum"),
            search: Some("PaDs percussion"),
            ..CatalogFilter::default()
        },
        &["--category", "drum", "--search", "PaDs percussion"],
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
