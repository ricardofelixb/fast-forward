//! The instrument picker reads and edits the live session.
#![forbid(unsafe_code)]

use std::{
    env,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/patch.rs"]
mod patch;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use egui::{Event, Key, Modifiers, PointerButton, Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use ff_core::{CatalogEntry, CatalogKind};
use ff_engine::{Session, audio::AudioOptions};
use patch::{execute, frame, press, session};
use serde_json::json;

const HINT: &str = "/ or Ctrl+F search  Left/Right category\nUp/Down browse  Enter choose  Space hear\nDel delete  Esc clear/close  B close";

// The picker can pad or shorten a name to fit the name column.
fn row(label: &str) -> By<'_> {
    By::new().predicate(move |node| {
        node.label().is_some_and(|text| {
            let mut expected = label.split_whitespace();
            text.split_whitespace().all(|shown| {
                expected.next().is_some_and(|full| {
                    shown == full
                        || shown
                            .strip_suffix('…')
                            .is_some_and(|prefix| full.starts_with(prefix))
                })
            }) && expected.next().is_none()
        })
    })
}

#[test]
fn an_open_picker_cannot_assign_to_a_track_that_inherits_its_id() {
    let handle = session();
    execute(&handle, "track add", &["Other"]);
    execute(&handle, "patch new", &["alternate"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label_contains("Instrument  t1");
    ui.get_by_label("Project").click();
    ui.run();
    ui.get_by_label_contains(">   alternate");

    execute(&handle, "track move", &["t1", "2"]);
    press(&mut ui, Key::Enter);

    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].patch(), Some("init"));
    assert_eq!(project.tracks()[1].patch(), Some("alternate"));
}

#[test]
fn installed_plugin_can_be_searched_chosen_and_undone() {
    if !plugin::in_fixture("installed_plugin_can_be_searched_chosen_and_undone") {
        return;
    }
    let handle = session();
    let before = handle.snapshot();
    let undo_depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Plugins").click();
    ui.run();
    ui.get(row("> Fixture Synth   plugin  Fast Forward"));
    assert!(ui.query_by_label_contains("Fixture Effect").is_none());

    press(&mut ui, Key::Slash);
    ui.event(Event::Text("fIXTURE mIDI1".into()));
    ui.run();
    ui.get(row("> Fixture MIDI1 Synth plugin"));
    assert!(ui.query(row("Fixture Synth plugin Fast Forward")).is_none());
    press(&mut ui, Key::Enter);
    press(&mut ui, Key::Space);
    assert!(ui.query_by_label_contains("Playing ").is_none());
    assert_eq!(handle.status().undo_depth, undo_depth);
    press(&mut ui, Key::Enter);
    assert!(ui.query_by_label_contains("Instrument  t1").is_none());
    assert_eq!(
        handle.snapshot().tracks()[0].clap_id(),
        Some("ff.fixture.midi")
    );
    assert_eq!(handle.status().undo_depth, undo_depth + 1);

    press(&mut ui, Key::B);
    ui.get_by_label("Plugins").click();
    ui.run();
    ui.get(row("> * Fixture MIDI1 Synth plugin"));
    press(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, undo_depth + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before);
}

#[test]
fn presets_index_filter_and_load_without_closing_the_picker() {
    if !plugin::in_fixture("presets_index_filter_and_load_without_closing_the_picker") {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap());
    let presets = root.join("presets");
    std::fs::create_dir(&presets).unwrap();
    std::fs::write(presets.join("broken.ffpreset"), "Broken\nff.fixture\nbad").unwrap();

    let handle = session();
    execute(&handle, "track add", &["Other"]);
    execute(&handle, "track arm", &["t1"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    assert!(ui.query_by_label("Presets").is_none());
    execute(&handle, "track plugin", &["t1", "ff.fixture"]);
    ui.run(); // Settle the modal after the category list changes size.
    ui.get_by_label("Plugins").click();
    ui.run();
    ui.get(row("> * Fixture Synth plugin Fast Forward"));
    ui.get_by_label("Presets");
    press(&mut ui, Key::ArrowRight);
    assert!(
        ui.get_by_label("Indexing presets…")
            .accesskit_node()
            .is_disabled()
    );
    finish_indexing(&mut ui);
    ui.get_by_label_contains("Loud");
    press(&mut ui, Key::Slash);
    ui.event(Event::Text("quiet DYNAMICS pack".into()));
    ui.step();
    let quiet = row("> Quiet Dynamics Fixture Pack");
    ui.get(quiet.clone());
    assert!(ui.query_by_label_contains("Loud").is_none());
    press(&mut ui, Key::Enter);
    assert!(ui.query_by_label_contains("Space hear").is_none());
    execute(&handle, "track arm", &["t2"]);
    let before = handle.status();
    press(&mut ui, Key::Space);
    assert!(ui.query_by_label_contains("Playing ").is_none());
    assert_eq!(handle.status().revision, before.revision);
    press(&mut ui, Key::Enter);
    ui.get(quiet);
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    assert_eq!(handle.snapshot().tracks()[1].patch(), Some("init"));
    let level = ff_core::Command::parse_text("plugin param get", &["t1", "Level"]).unwrap();
    assert_eq!(
        handle.execute(level.into()).result.unwrap()["param"]["value"],
        0.25
    );

    press(&mut ui, Key::Escape);
    ui.get_by_label_contains("Broken").click();
    ui.run();
    ui.get_by_label("invalid fixture preset level");
    ui.get_by_label_contains("Instrument  t1");
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);

    execute(&handle, "track plugin", &["t1", "ff.fixture.midi"]);
    ui.step();
    assert!(ui.query_by_label_contains("Loud").is_none());
    finish_indexing(&mut ui);
    assert!(ui.query_by_label("Presets").is_none());
    execute(&handle, "track plugin", &["t1", "ff.fixture"]);
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label_contains("Loud"); // The original plugin's rows are already cached.
}

home::test_in_temporary_home!(folder_presets_are_marked_and_load_once {
    if !plugin::in_fixture("folder_presets_are_marked_and_load_once") {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap());
    std::fs::write(root.join("fixture-folder.clap"), []).unwrap();
    let folder = root.join("Keys");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Warm.ffpreset"), "Warm\nff.fixture.folder\n0.5").unwrap();
    let handle = session();
    execute(&handle, "plugin preset folder set", &["ff.fixture.folder", folder.to_str().unwrap()]);
    execute(&handle, "track plugin", &["t1", "ff.fixture.folder"]);
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Presets").click();
    ui.run();
    finish_indexing(&mut ui);
    ui.get(row("> Warm Keys Folder"));
    press(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let level = ff_core::Command::parse_text("plugin param get", &["t1", "Level"]).unwrap();
    assert_eq!(handle.execute(level.into()).result.unwrap()["param"]["value"], 0.5);
});

fn finish_indexing(ui: &mut Harness<'_>) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while ui.query_by_label("Indexing presets…").is_some() {
        assert!(Instant::now() < deadline, "preset index never completed");
        thread::sleep(Duration::from_millis(5));
        ui.step();
    }
}

fn note_name(pitch: ff_core::Pitch) -> String {
    let midi = pitch.midi();
    let note = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][usize::from(midi % 12)];
    let octave = i16::from(midi / 12) - 1;
    format!("{note}{octave}")
}

fn audition_message(entry: CatalogEntry<'_>) -> String {
    let reference = entry.id.reference();
    match entry.preview.default_note() {
        Some(note) => format!("Playing {reference} at {}.", note_name(note.pitch)),
        None => format!("Playing {reference}."),
    }
}

home::test_in_temporary_home!(shadowed_picker_rows_keep_separate_selection_and_edit_policies {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("growth.ffp");
    std::fs::write(
        &path,
        include_bytes!("../../ff-core/tests/fixtures/pre-growth.ffp"),
    )
    .unwrap();
    let handle = Session::start_with_options(
        Some(path),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut ui = frame(&handle);
    for key in [Key::I, Key::Tab, Key::Tab, Key::B] {
        press(&mut ui, key);
    }
    ui.get(row("> * pad project patch —"));
    ui.get(row("pad factory patch pad"));
    press(&mut ui, Key::Enter);
    assert!(!handle.status().dirty);
    ui.get_by_label("pad");
    press(&mut ui, Key::ArrowRight);
    assert_eq!(
        handle.snapshot().patch("pad").unwrap().blocks()[0].value("wave"),
        Some(json!("square"))
    );
    assert_eq!(handle.status().undo_depth, 1);

    press(&mut ui, Key::B);
    press(&mut ui, Key::Home);
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Playing factory:pad at C4.");
    press(&mut ui, Key::Enter);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:pad"));
    ui.get_by_label("pad (factory)");
    press(&mut ui, Key::B);
    ui.get(row("> * pad factory patch pad"));
    ui.get(row("pad project patch —"));
    press(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, 2);

    press(&mut ui, Key::ArrowLeft);
    ui.get_by_label_contains("y copies it to pad-1");
    press(&mut ui, Key::Y);
    let project = handle.snapshot();
    let copy = project.patch("pad-1").unwrap();
    let factory = project.patch("factory:pad").unwrap();
    assert_eq!(copy.blocks()[1..], factory.blocks()[1..]);
    assert_eq!(copy.cables(), factory.cables());
    assert_eq!(project.tracks()[0].patch(), Some("pad-1"));
    assert_eq!(handle.status().undo_depth, 3);
});

home::test_in_temporary_home!(kit_and_pad_choosers_distinguish_shadowed_sounds {
    let handle = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rack-shadow.ffp");
    handle.snapshot().save(&file).unwrap();
    let mut project: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    project["patches"] = json!([{ "name": "init", "blocks": [], "cables": [] }]);
    project["kits"] = json!([{ "name": "drums", "pads": [] }]);
    std::fs::write(&file, project.to_string()).unwrap();
    execute(&handle, "open", &[file.to_str().unwrap(), "--discard"]);

    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    for origin in ["factory", "project"] {
        ui.get_by_label("Assign kit").click();
        ui.run();
        ui.get_by_label_contains(&format!("drums ({origin})"))
            .click();
        ui.run();
        ui.get_by_label(&format!("drums ({origin} kit)"));
        let expected = if origin == "factory" {
            "factory:drums"
        } else {
            "drums"
        };
        assert_eq!(handle.snapshot().tracks()[0].patch(), Some(expected));
    }

    press(&mut ui, Key::Insert);
    ui.input_mut().events.push(Event::Text("38".into()));
    ui.key_press(Key::Enter);
    ui.run_steps(8);
    ui.get_by_label_contains("Target patch for MIDI 38");
    assert!(ui.query_by_label_contains("drums (factory)").is_none());
    ui.get_by_label_contains("init (factory)").click();
    ui.run();
    let before = handle.snapshot();
    assert_eq!(before.kits()[0].pads()[0].patch, "factory:init");

    press(&mut ui, Key::Enter);
    press(&mut ui, Key::End);
    press(&mut ui, Key::Enter);
    let after = handle.snapshot();
    assert_eq!(after.kits()[0].pads()[0].patch, "init");
    assert_eq!(after.tracks()[0].patch(), Some("drums"));

    for (key, text) in [(Key::R, "F2"), (Key::L, "My snare")] {
        press(&mut ui, key);
        ui.key_press_modifiers(Modifiers::CTRL, Key::A);
        ui.step();
        ui.input_mut().events.push(Event::Text(text.into()));
        press(&mut ui, Key::Enter);
    }
    let after = handle.snapshot();
    assert_eq!(after.kits()[0].pads()[0].pitch.midi(), 41);
    assert_eq!(after.kits()[0].pads()[0].label, "My snare");
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().kits()[0].pads(), []);
});

home::test_in_temporary_home!(b_opens_the_armed_tracks_instruments_in_patch_list_order {
    let handle = session();
    execute(&handle, "track rename", &["t1", "lead"]);
    execute(&handle, "patch new", &["z-pad"]);
    execute(&handle, "patch new", &["a-pad"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Instrument  t1 lead");
    ui.get_by_label(HINT);

    press(&mut ui, Key::Home);
    let project = handle.snapshot();
    for (index, entry) in project.catalog().enumerate() {
        if index != 0 {
            press(&mut ui, Key::ArrowDown);
            ui.get_by_label(&audition_message(entry));
        }
        let kind = match entry.kind() {
            CatalogKind::Patch => "patch",
            CatalogKind::Kit => "kit",
        };
        let current = if entry.id.name == "pad" { "* " } else { "" };
        ui.get(row(&format!(
            "> {current}{} {} {kind} {}",
            entry.id.name,
            entry.id.origin.as_str(),
            entry.category.unwrap_or("—")
        )));
    }
});

home::test_in_temporary_home!(picker_and_panel_keep_shadowed_factory_patch_separate {
    let handle = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shadow.ffp");
    handle.snapshot().save(&file).unwrap();
    let mut project: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    project["patches"] = serde_json::json!([{ "name": "init", "blocks": [], "cables": [] }]);
    std::fs::write(&file, project.to_string()).unwrap();
    execute(&handle, "open", &[file.to_str().unwrap(), "--discard"]);

    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get(row("> * init project patch —"));
    ui.get(row("init factory patch basic"));
    let before = handle.status();
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label("Playing factory:init at C4.");
    assert_eq!(handle.status().revision, before.revision);
    press(&mut ui, Key::Enter);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:init"));
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);

    press(&mut ui, Key::B);
    ui.run(); // Reopening from a one-row category must settle before the next click.
    ui.get_by_label("Project").click();
    ui.run();
    ui.get_by_label("Playing init at C4.");
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:init"));
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    ui.get_by_label(">   init  project  patch  —").click();
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init"));
    assert_eq!(handle.status().undo_depth, before.undo_depth + 2);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:init"));

    for key in [Key::I, Key::Tab, Key::Tab, Key::ArrowRight, Key::Y] {
        press(&mut ui, key);
    }
    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].patch(), Some("init-1"));
    assert_ne!(project.patch("init-1").unwrap().blocks(), []);
    assert_eq!(project.patch("init").unwrap().blocks(), []);
});

home::test_in_temporary_home!(choosing_with_the_keyboard_is_one_undo_step {
    let handle = session();
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    press(&mut ui, Key::ArrowDown);
    ui.get(row("> pad factory patch pad"));
    press(&mut ui, Key::Enter);

    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:pad"));
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    assert!(ui.query_by_label(HINT).is_none());
    ui.get_by_label("Applied track patch.");
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init"));
});

home::test_in_temporary_home!(browsing_plays_the_first_pitch_across_clips_and_space_repeats_the_highlight {
    let handle = session();
    for start in ["0", "8", "16"] {
        execute(&handle, "clip add", &["t1", start, "4"]);
    }
    for (pitch, start) in [("C1", "16"), ("C1", "10"), ("E2", "9"), ("C2", "9")] {
        execute(&handle, "note add", &["t1", pitch, start, "1"]);
    }
    let before = handle.status();
    let mut ui = frame(&handle);
    for key in [Key::Space, Key::Space] {
        press(&mut ui, key);
    }
    ui.get_by_label("Applied stop.");
    press(&mut ui, Key::B);
    press(&mut ui, Key::ArrowUp); // Already at the first row.
    ui.get_by_label("Applied stop.");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Playing factory:pad at C2.");
    assert!(ui.query_by_label("Command output").is_none());
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init"));

    press(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    press(&mut ui, Key::B);
    ui.get_by_label("Applied track patch.");
    press(&mut ui, Key::Space);
    ui.get_by_label("Playing factory:pad at C2.");
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
    assert!(ui.query_by_label("Command output").is_none());
});

home::test_in_temporary_home!(picker_auditions_single_drums_at_reference_pitch_and_kit_pads_at_play_pitch {
    let handle = session();
    execute(&handle, "track patch", &["t1", "factory:kick"]);
    execute(&handle, "note add", &["t1", "C8", "0", "1"]);
    let before = handle.status();
    let project = handle.snapshot();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get(row("> * kick factory patch drums"));
    press(&mut ui, Key::Space);
    ui.get_by_label("Playing factory:kick at G1.");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Playing factory:snare at D3.");
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.status().dirty, before.dirty);
    assert!(std::sync::Arc::ptr_eq(&project, &handle.snapshot()));

    press(&mut ui, Key::Escape);
    execute(&handle, "kit new", &["my-kit"]);
    execute(
        &handle,
        "kit pad set",
        &["my-kit", "D2", "factory:kick", "--pitch", "F3"],
    );
    execute(&handle, "track patch", &["t1", "my-kit"]);
    let before = handle.status();
    press(&mut ui, Key::I);
    ui.get_by_label("Assign kit").click();
    ui.run();
    press(&mut ui, Key::Home);
    press(&mut ui, Key::Space);
    ui.get_by_label("Playing factory:drums.");
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::P);
    ui.get_by_label("Playing my-kit, pad 38.");

    press(&mut ui, Key::Enter);
    press(&mut ui, Key::Space);
    ui.get_by_label("Playing factory:kick at F3.");
    press(&mut ui, Key::Escape);

    press(&mut ui, Key::Insert);
    ui.input_mut().events.push(Event::Text("39".into()));
    ui.key_press(Key::Enter);
    ui.run_steps(8);
    ui.get_by_label_contains("Target patch for MIDI 39");
    let project = handle.snapshot();
    let drum_row = project
        .catalog()
        .filter(|entry| entry.patch().is_some())
        .position(|entry| entry.id.reference() == "factory:kick")
        .unwrap();
    for _ in 0..drum_row {
        press(&mut ui, Key::ArrowDown);
    }
    press(&mut ui, Key::Space);
    ui.get_by_label("Playing factory:kick at C4.");
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);

    press(&mut ui, Key::Enter);
    let project = handle.snapshot();
    let pad = &project.resolve_kit("my-kit").unwrap().0.pads()[1];
    assert_eq!(pad.note.midi(), 39);
    assert_eq!(pad.patch, "factory:kick");
    assert_eq!(pad.pitch.midi(), 60);
});

home::test_in_temporary_home!(browsing_an_empty_track_uses_c4 {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Playing factory:pad at C4.");
    assert!(ff_ui::shortcut_commands().any(|name| name == "patch audition"));
});

home::test_in_temporary_home!(closing_or_choosing_the_current_patch_does_not_edit_the_project {
    let handle = session();
    let before = handle.status();
    let mut ui = frame(&handle);
    for key in [Key::Enter, Key::Escape, Key::B] {
        press(&mut ui, Key::B);
        ui.get(row("> * init factory patch basic"));
        press(&mut ui, key);
        assert!(ui.query_by_label(HINT).is_none());
        assert_eq!(handle.status().revision, before.revision, "{key:?}");
        assert_eq!(handle.status().undo_depth, before.undo_depth, "{key:?}");
    }
});

home::test_in_temporary_home!(navigation_clamps_and_repeats_without_wrapping {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    let project = handle.snapshot();
    let last = project.catalog().last().unwrap();
    assert_eq!(last.kind(), CatalogKind::Kit);
    let last_row = format!("> {} factory kit drums", last.id.name);
    for (key, label, patch) in [
        (Key::ArrowUp, "> * init factory patch basic", None),
        (Key::J, "> pad factory patch pad", Some("pad")),
        (Key::K, "> * init factory patch basic", Some("init")),
        (Key::End, &last_row, Some(last.id.name)),
        (Key::ArrowDown, &last_row, Some(last.id.name)),
        (Key::Home, "> * init factory patch basic", Some("init")),
    ] {
        press(&mut ui, key);
        ui.get(row(label));
        if let Some(patch) = patch {
            let reference = format!("factory:{patch}");
            let entry = project.resolve_sound(&reference).unwrap();
            ui.get_by_label(&audition_message(entry));
        }
    }
    for (key, label, patch) in [
        (Key::ArrowDown, "> sub-bass factory patch bass", "sub-bass"),
        (Key::ArrowUp, "> * init factory patch basic", "init"),
        (Key::J, "> sub-bass factory patch bass", "sub-bass"),
        (Key::K, "> * init factory patch basic", "init"),
    ] {
        // Two key-down events without a release model a held key and its repeat.
        ui.key_down(key);
        ui.step();
        ui.key_down(key);
        ui.step();
        ui.get(row(label));
        ui.get_by_label(&format!("Playing factory:{patch} at C4."));
        ui.key_up(key);
        ui.step();
    }
});

home::test_in_temporary_home!(a_click_assigns_the_patch_and_refreshes_the_patch_panel {
    let handle = session();
    let mut ui = frame(&handle);
    for key in [Key::I, Key::Tab, Key::Tab, Key::B] {
        press(&mut ui, key);
    }
    ui.get(row("pad factory patch pad")).click();
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:pad"));
    assert!(ui.query_by_label(HINT).is_none());
    ui.get_by_label("pad (factory)");
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init"));
});

home::test_in_temporary_home!(preview_and_assignment_stay_with_the_opening_armed_note_track {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track add", &["Drums", "--audio"]);
    execute(&handle, "track arm", &["t1"]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "D2", "0", "1"]);
    let mut ui = frame(&handle);
    ui.get_by_label_contains("Drums  audio").click();
    ui.run();
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::B);
    ui.get_by_label_contains("Instrument  t1");
    execute(&handle, "track arm", &["t2"]);
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Playing factory:pad at D2.");
    press(&mut ui, Key::Enter);
    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].patch(), Some("factory:pad"));
    assert_eq!(project.tracks()[1].patch(), Some("init"));
});

home::test_in_temporary_home!(removing_the_pickers_track_closes_it_even_when_another_track_remains {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label_contains("Instrument  t1");
    execute(&handle.clone(), "track remove", &["t1"]);
    ui.step();
    ui.get_by_label("Track t1 is gone.");
    assert!(ui.query_by_label(HINT).is_none());
});

#[test]
fn opening_without_a_track_explains_what_to_do() {
    let handle = session();
    execute(&handle, "track remove", &["t1"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Add a track first (A).");
    assert!(ui.query_by_label(HINT).is_none());
}

home::test_in_temporary_home!(the_picker_blocks_shortcuts_and_clicks_outside {
    let handle = session();
    let before = handle.status();
    let mut ui = frame(&handle);
    let mute = ui.get_by_label("mute t1").rect().center();
    for key in [
        Key::Tab,
        Key::B,
        Key::ArrowRight,
        Key::A,
        Key::Space,
        Key::Q,
        Key::Colon,
        Key::Questionmark,
        Key::Tab,
        Key::I,
    ] {
        press(&mut ui, key);
    }
    ui.get_by_label("Project").click_secondary();
    ui.run();
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos: mute,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    ui.run();
    ui.get_by_label("> * init  factory  patch  basic");
    assert!(!handle.snapshot().tracks()[0].muted());
    assert!(!handle.status().transport.playing);
    assert!(!handle.is_quitting());
    assert!(ui.query_by_label_contains("unsaved changes").is_none());
    ui.get(By::new().role(Role::TextInput).value(""));
    assert!(ui.query_by_label("Keys").is_none());
    assert!(ui.query_by_label("CABLES").is_none());
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.snapshot().tracks().len(), 1);
});

#[test]
fn b_types_in_the_prompt_and_does_not_open_over_other_overlays() {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::Colon);
    ui.input_mut().events.extend([
        Event::Key {
            key: Key::B,
            physical_key: Some(Key::B),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text("b".into()),
    ]);
    ui.step();
    ui.get(By::new().role(Role::TextInput).value("b"));
    assert!(ui.query_by_label(HINT).is_none());
    ui.key_up(Key::B);
    press(&mut ui, Key::Escape);

    press(&mut ui, Key::Questionmark);
    press(&mut ui, Key::B);
    assert!(ui.query_by_label(HINT).is_none());
    press(&mut ui, Key::Enter);
    ui.run();
    let description = ui.get_by_label("Choose instrument").rect();
    let tracks = ui.get_by_label("Tracks").rect();
    let shortcut = ui.get_by_label("B").rect();
    assert!((shortcut.top() - description.top()).abs() < 1.0);
    assert!(shortcut.top() > tracks.bottom() && description.left() > shortcut.right());
    ui.get_by_label("Instrument picker");
    let category_help = ui.get_by_label("Browse categories or click one").rect();
    assert!(
        ui.query_all(By::new().label("Left / Right"))
            .any(|keys| (keys.rect().top() - category_help.top()).abs() < 1.0)
    );
    ui.get_by_label("Assign highlighted instrument");
    ui.get_by_label("Hear the highlighted patch");
    ui.get_by_label("Focus search");
    ui.get_by_label("Down / Enter");
    ui.get_by_label("Return from search to results");
    ui.get_by_label("Close; Esc clears search first");
    assert!(ui.query_by_label(HINT).is_none());
    press(&mut ui, Key::Escape);

    ui.key_press_modifiers(Modifiers::CTRL, Key::O);
    ui.step();
    press(&mut ui, Key::B);
    ui.get_by_label("Unsaved changes:");
    assert!(ui.query_by_label(HINT).is_none());
    press(&mut ui, Key::Escape);

    for key in [Key::I, Key::Tab, Key::Tab, Key::ArrowRight, Key::B] {
        press(&mut ui, key);
    }
    ui.get_by_label_contains("y copies it to init-1");
    assert!(ui.query_by_label(HINT).is_none());
}

home::test_in_temporary_home!(live_patch_changes_keep_the_cursor_on_the_same_patch_or_row {
    let handle = session();
    let other = handle.clone();
    execute(&other, "patch new", &["before"]);
    execute(&other, "patch new", &["picked"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Project").click();
    ui.run();
    press(&mut ui, Key::End);
    ui.get_by_label(">   picked  project  patch  —");

    execute(&other, "patch new", &["after"]);
    execute(&other, "track patch", &["t1", "pad"]);
    ui.step();
    ui.get_by_label("    after   project  patch  —");
    assert!(ui.query_by_label_contains("pad  factory  patch").is_none());

    execute(&other, "patch remove", &["before"]);
    ui.step();
    ui.get_by_label(">   picked  project  patch  —");
    execute(&other, "patch rename", &["picked", "renamed"]);
    ui.step();
    ui.get_by_label(">   renamed  project  patch  —");
    execute(&other, "patch remove", &["renamed"]);
    ui.step();
    ui.get_by_label(">   after  project  patch  —");
    execute(&other, "patch remove", &["after"]);
    ui.step();
    ui.get_by_label("No patches in this category.");
    let before = handle.status();
    for key in [Key::Home, Key::End, Key::ArrowDown, Key::Space, Key::Enter] {
        press(&mut ui, key);
        ui.get_by_label("No patches in this category.");
        assert_eq!(handle.status().revision, before.revision);
    }
    execute(&other, "patch new", &["new"]);
    ui.step();
    ui.get_by_label(">   new  project  patch  —");
});

home::test_in_temporary_home!(the_cursor_and_key_hint_stay_visible_in_a_short_window {
    let handle = session();
    for index in 0..20 {
        execute(&handle, "patch new", &[&format!("patch-{index:02}")]);
    }
    execute(&handle, "track patch", &["t1", "patch-18"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(940.0, 250.0));
    ui.step();
    press(&mut ui, Key::B);
    ui.get_by_label("Project").click();
    ui.run();
    for (key, label) in [
        (None, "> * patch-18  project  patch  —"),
        (Some(Key::Home), ">   patch-00  project  patch  —"),
        (Some(Key::End), ">   patch-19  project  patch  —"),
    ] {
        if let Some(key) = key {
            press(&mut ui, key);
        }
        ui.step();
        let heading = ui.get_by_label_contains("Instrument  t1").rect();
        let project = ui.get_by_label("Project").rect();
        let row = ui.get_by_label(label).rect();
        let hint = ui.get_by_label(HINT).rect();
        assert!(
            heading.min.y >= 0.0 && hint.max.y <= 250.0,
            "{heading:?} {hint:?}"
        );
        assert!(
            row.min.y >= project.max.y && row.max.y <= hint.min.y,
            "{row:?} not between {project:?} and {hint:?}"
        );
    }
});
