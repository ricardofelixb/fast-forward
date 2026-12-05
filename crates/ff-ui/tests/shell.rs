//! Keyboard and project updates in the same UI used by the native window.
#![forbid(unsafe_code)]

use egui::{Key, ViewportCommand, ViewportId};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{Command, registry};
use ff_engine::{Session, audio::AudioOptions};
use ff_ui::{APP_ID, App, UiOptions, shortcut_commands};

#[test]
fn wayland_app_id_matches_the_launcher_entry() {
    assert_eq!(APP_ID, "fast-forward");
}

fn options() -> UiOptions {
    UiOptions {
        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
    }
}

#[test]
fn keyboard_and_other_clients_change_the_same_project() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let add = || Command::parse_text("track add", &[]).unwrap().into();
    handle.execute(add()).result.unwrap();
    handle.execute(add()).result.unwrap();
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options()))
            .show(ui);
    });
    harness.get_by_label_contains("t1 ");
    harness.get_by_label_contains("t2 ");
    harness.key_press(Key::ArrowDown);
    harness.step();
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    harness.key_press(Key::M);
    harness.step();
    assert!(handle.snapshot().tracks()[1].muted());
    handle.execute(Command::Undo.into()).result.unwrap();
    assert!(!handle.snapshot().tracks()[1].muted());
    let other = handle.clone();
    other.execute(add()).result.unwrap();
    harness.step();
    harness.get_by_label_contains("t3 ");
    harness.key_press(Key::Space);
    harness.step();
    assert!(handle.status().transport.playing);
    harness.key_press(Key::Q);
    harness.step();
    harness.get_by_label_contains("unsaved changes: s save, d discard, Esc cancel");
    assert!(!handle.is_quitting());
    harness.key_down(Key::D);
    harness.step();
    assert!(handle.is_quitting());
    assert!(
        harness.output().viewport_output[&ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::Close)
    );
}

#[test]
fn shortcuts_name_registry_commands() {
    for command in shortcut_commands() {
        assert!(
            registry().iter().any(|spec| spec.name == command),
            "{command}"
        );
    }
}
