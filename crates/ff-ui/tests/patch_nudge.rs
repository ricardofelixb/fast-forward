//! Patch keys edit a real session and share its undo history.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, Modifiers, Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Project, registry};
use ff_engine::SessionHandle;
use ff_ui::shortcut_commands;
use patch::{execute, frame, press, session};
use serde_json::{Value, json};

fn focus_patch(ui: &mut Harness<'_>) {
    for key in [Key::I, Key::Tab] {
        press(ui, key);
    }
}

fn focus_parameter(ui: &mut Harness<'_>, selected_label: &str) {
    focus_patch(ui);
    for _ in 0..32 {
        if ui.query_by_label(selected_label).is_some() {
            return;
        }
        press(ui, Key::ArrowDown);
    }
    ui.get_by_label(selected_label);
}

fn value(handle: &SessionHandle, block: usize, name: &str) -> Value {
    let project = handle.snapshot();
    let patch = project
        .patch(project.tracks()[0].patch().expect("native note track"))
        .expect("track patch");
    patch.blocks()[block]
        .value(name)
        .expect("catalog parameter")
}

#[test]
fn cutoff_nudges_use_the_live_value_and_add_one_undo_step_each() {
    let handle = session();
    execute(&handle, "patch new", &["mypad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    execute(&handle, "track add", &[]);
    execute(&handle, "block set", &["mypad", "filter1.cutoff", "2000"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    focus_parameter(&mut ui, "> cutoff: 2000 Hz");
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::ArrowRight);
    assert_eq!(value(&handle, 1, "cutoff"), json!(2100.0));
    assert_eq!(handle.status().undo_depth, base + 1);
    execute(&handle, "undo", &[]);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    ui.step();
    assert_eq!(value(&handle, 1, "cutoff"), json!(1500.0));
    assert_eq!(handle.status().undo_depth, base + 1);

    execute(
        &handle.clone(),
        "block set",
        &["mypad", "filter1.cutoff", "20000"],
    );
    let at_limit = handle.status();
    press(&mut ui, Key::ArrowRight);
    assert_eq!(handle.status().revision, at_limit.revision);
    assert_eq!(handle.status().undo_depth, at_limit.undo_depth);
    assert_eq!(value(&handle, 1, "cutoff"), json!(20000.0));

    press(&mut ui, Key::Enter);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("block set mypad filter1.cutoff "),
    );
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::ArrowDown);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
}

#[test]
fn choices_integers_and_range_based_steps_follow_the_catalog() {
    let handle = session();
    execute(&handle, "patch new", &["mypad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    focus_patch(&mut ui);
    press(&mut ui, Key::ArrowLeft);
    assert_eq!(handle.status().undo_depth, base);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(value(&handle, 0, "wave"), json!("sine"));
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(value(&handle, 0, "octave"), json!(1));
    press(&mut ui, Key::ArrowDown);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(value(&handle, 0, "semi"), json!(1));
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(value(&handle, 0, "detune"), json!(2.0));
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    assert_eq!(value(&handle, 0, "detune"), json!(22.0));
    assert_eq!(handle.status().undo_depth, base + 5);
}

#[test]
fn repeated_resonance_nudges_show_and_save_a_clean_decimal() {
    let handle = session();
    execute(&handle, "patch new", &["mypad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    let mut ui = frame(&handle);
    focus_parameter(&mut ui, "> resonance: 0.1");
    assert_eq!(value(&handle, 1, "resonance"), json!(0.1));
    for _ in 0..5 {
        press(&mut ui, Key::ArrowRight);
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mypad.ffp");
    execute(&handle, "save", &[path.to_str().unwrap()]);
    let saved = Project::load(&path).unwrap();
    assert_eq!(
        saved.patch("mypad").unwrap().blocks()[1].value("resonance"),
        Some(json!(0.15))
    );
    ui.get_by_label("> resonance: 0.15");
}

#[test]
fn copying_a_factory_patch_is_confirmed_and_undone_as_one_edit() {
    let handle = session();
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    focus_patch(&mut ui);
    let question = "init is a factory patch: y copies it to init-1 and edits the copy, Esc cancels";
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label(question);
    press(&mut ui, Key::Escape);
    assert!(ui.query_by_label(question).is_none());
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, base);

    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::Y);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init-1"));
    assert_eq!(value(&handle, 0, "wave"), json!("sine"));
    assert_eq!(handle.status().undo_depth, base + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before);

    execute(&handle, "patch new", &["init-1"]);
    execute(&handle, "patch new", &["init-3"]);
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label_contains("y copies it to init-2");
}

#[test]
fn cursor_scrolls_to_the_last_parameter_in_a_short_window() {
    let handle = session();
    let mut ui = frame(&handle);
    ui.set_size(vec2(940.0, 250.0));
    ui.step();
    focus_patch(&mut ui);
    for _ in 0..20 {
        press(&mut ui, Key::ArrowDown);
    }
    ui.step();
    let row = ui.get_by_label_contains("gain: 0.9").rect();
    assert!(row.min.y > 30.0 && row.max.y < 220.0, "gain row: {row:?}");
    press(&mut ui, Key::Enter);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("block set init amp1.gain "),
    );
}

#[test]
fn patch_keys_appear_in_help_and_send_only_registered_commands() {
    let handle = session();
    let mut ui = frame(&handle);
    focus_patch(&mut ui);
    press(&mut ui, Key::Questionmark);
    ui.get_by_label("Patch panel");
    ui.get_by_label("Type an exact value");
    assert!(ui.query_by_label("Toggle detail view (Device)").is_none());
    let nudge = ui.get_by_label("Nudge by a large step").rect();
    assert!(ui.get_all_by_label("Shift+Left/Right").any(|key| {
        let key = key.rect();
        (key.top() - nudge.top()).abs() < 1.0 && key.right() < nudge.left()
    }));
    press(&mut ui, Key::Enter);
    ui.run();
    ui.get_by_label("Toggle detail view (Device)");
    ui.get_by_label("Switch Clip / Device view");
    ui.get_by_label("Focus track or return effects");
    let commands: Vec<_> = shortcut_commands().collect();
    for name in ["block set", "batch", "patch new", "track patch"] {
        assert!(commands.contains(&name));
        assert!(registry().iter().any(|spec| spec.name == name));
    }
}
