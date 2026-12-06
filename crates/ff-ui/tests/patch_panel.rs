//! The patch panel reads the selected track and its live patch from the session.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchPhase, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use patch::{execute, frame, press, session};
use serde_json::json;

#[test]
fn rack_edits_keep_notes_and_use_the_same_panel_for_keys_and_clicks() {
    let handle = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rack.ffp");
    execute(&handle, "save", &[file.to_str().unwrap()]);
    execute(&handle, "patch new", &["sampled"]);
    execute(&handle, "block add", &["sampled", "sampler"]);
    execute(
        &handle,
        "sample set",
        &[
            "sampled",
            "sampler1",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../ff-engine/tests/fixtures/tone-stereo.flac"
            ),
        ],
    );
    execute(&handle, "note add", &["t1", "36", "0", "1"]);
    execute(&handle, "note add", &["t1", "71", "1", "1"]);
    execute(&handle, "track add", &[]);
    let before = handle.snapshot();
    let history = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    ui.get_by_label("New kit").click();
    ui.run();
    submit(&mut ui, "home-kit");
    assert_eq!(handle.snapshot().tracks()[0].patch(), "home-kit");
    assert_eq!(handle.status().undo_depth, history + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().kits(), []);
    ui.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), "home-kit");

    ui.get_by_label("Assign kit").click();
    ui.run();
    ui.get_by_label_contains("rack-studio (factory)").click();
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), "factory:rack-studio");
    assert!(ui.query_by_label("Routing").is_none());
    ui.get_by_label_contains("Play:");
    press(&mut ui, Key::ArrowRight);
    assert!(ui.query_by_label_contains("block set").is_none());
    press(&mut ui, Key::P);
    ui.get_by_label_contains("Playing factory:rack-studio");
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains("Copy factory kit");
    press(&mut ui, Key::Escape);
    assert_eq!(handle.snapshot().tracks()[0].patch(), "factory:rack-studio");

    let history = handle.status().undo_depth;
    ui.get_by_label("Copy kit").click();
    ui.run();
    submit(&mut ui, "my-studio");
    assert_eq!(handle.snapshot().tracks()[0].patch(), "my-studio");
    assert_eq!(handle.status().undo_depth, history + 1);
    ui.get_by_label("Replace pad").click();
    ui.run_steps(8);
    assert!(
        ui.query_by_label_contains("rack-studio (factory)")
            .is_none()
    );
    ui.get_by_label("> * hit-studio-kick (factory)").hover();
    ui.step();
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, -100.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    ui.run_steps(8);
    ui.get_by_label_contains("sampled (project)").click();
    ui.run();
    let after = handle.snapshot();
    let (kit, _) = after.resolve_kit("my-studio").unwrap();
    assert_eq!(kit.pads()[0].patch, "sampled");
    assert_eq!(after.tracks()[0].patch(), "my-studio");
    assert_eq!(after.tracks()[0].clips(), before.tracks()[0].clips());
    assert_eq!(
        after.patch("sampled").unwrap(),
        before.patch("sampled").unwrap()
    );
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    let after = handle.snapshot();
    assert_ne!(
        after.resolve_kit("my-studio").unwrap().0.pads()[0].patch,
        "sampled"
    );
    assert_eq!(after.tracks()[0].clips(), before.tracks()[0].clips());

    press(&mut ui, Key::Tab);
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("Routing");
}

fn submit(ui: &mut Harness<'_>, text: &str) {
    ui.input_mut().events.push(Event::Text(text.into()));
    press(ui, Key::Enter);
    ui.run();
}

#[test]
fn panel_lists_the_catalog_and_follows_external_edits_and_track_changes() {
    let handle = session();
    execute(&handle, "patch new", &["pad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "cable add",
        &["pad", "note.vel", "filter1.cutoff", "--amount", "12"],
    );
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    assert!(ui.query_by_label("Routing").is_none());
    press(&mut ui, Key::I);
    ui.get_by_label("pad");
    for label in [
        "osc1 osc",
        "wave: saw",
        "octave: 0 octaves",
        "semi: 0 semitones",
        "detune: 0 ct",
        "level: 1",
        "pitch: modulation only",
        "filter1 filter",
        "mode: lowpass",
        "cutoff: 20000 Hz",
        "resonance: 0.1",
        "keytrack: 0",
        "env1 env",
        "attack: 0.005 s",
        "decay: 0.1 s",
        "sustain: 0.7",
        "release: 0.15 s",
        "velocity: 1",
        "amp1 amp",
        "gain: 0.9",
    ] {
        ui.get_by_label_contains(label);
    }
    assert!(
        ui.query_by_label_contains("osc1.out → filter1.in")
            .is_none()
    );
    ui.get_by_label("Routing").click();
    ui.run();
    for label in [
        "osc1.out → filter1.in",
        "filter1.out → amp1.in",
        "env1.out → amp1.cv",
        "amp1.out → out.in",
        "note.vel → filter1.cutoff × 12 semitones",
    ] {
        ui.get_by_label_contains(label);
    }
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::Tab);
    ui.key_press_modifiers(Modifiers::ALT, Key::R);
    ui.run();
    assert!(
        ui.query_by_label_contains("osc1.out → filter1.in")
            .is_none()
    );
    ui.key_press_modifiers(Modifiers::ALT, Key::R);
    ui.run();
    ui.get_by_label_contains("osc1.out → filter1.in");
    press(&mut ui, Key::Tab);

    execute(
        &handle.clone(),
        "block set",
        &["pad", "filter1.cutoff", "2000"],
    );
    ui.step();
    ui.get_by_label_contains("cutoff: 2000 Hz");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("init (factory)");
    ui.get_by_label_contains("cutoff: 20000 Hz");
    press(&mut ui, Key::I);
    assert!(ui.query_by_label("Routing").is_none());
}

#[test]
fn narrow_inspector_graphs_share_edits_with_keyboard_undo_and_reopen() {
    let handle = session();
    execute(&handle, "patch new", &["pad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(&handle, "block set", &["pad", "filter1.cutoff", "2000"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(580.0, 760.0));
    ui.step();
    press(&mut ui, Key::I);
    ui.run();
    ui.get_by_label("sine").click();
    ui.run();
    let base = handle.snapshot();
    assert_eq!(
        base.patch("pad").unwrap().blocks()[0].value("wave"),
        Some(json!("sine"))
    );
    press(&mut ui, Key::ArrowRight);
    let before_drag = handle.snapshot();
    assert_eq!(
        before_drag.patch("pad").unwrap().blocks()[0].value("wave"),
        Some(json!("square"))
    );
    let history = handle.status().undo_depth;

    let graph = ui.get_by_label("Filter response").rect();
    assert!(graph.left() > 0.0 && graph.right() <= 580.0);
    let start = graph.center();
    let end = start + vec2(-graph.width() * 0.2, -graph.height() * 0.25);
    pointer_button(&mut ui, start, true);
    ui.event(Event::PointerMoved(end));
    ui.step();
    assert_eq!(handle.snapshot(), before_drag);
    assert!(ui.query_by_label_contains("cutoff: 2000 Hz").is_none());
    pointer_button(&mut ui, end, false);

    let after_filter = handle.snapshot();
    let filter = &after_filter.patch("pad").unwrap().blocks()[1];
    assert!(filter.value("cutoff").unwrap().as_f64().unwrap() < 2000.0);
    assert!(filter.value("resonance").unwrap().as_f64().unwrap() > 0.1);
    assert_eq!(handle.status().undo_depth, history + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before_drag);
    execute(&handle, "redo", &[]);
    assert_eq!(handle.snapshot(), after_filter);
    ui.run();

    let attack = ui.get_by_label("Attack handle").rect().center();
    let end = attack + vec2(24.0, 0.0);
    pointer_button(&mut ui, attack, true);
    ui.event(Event::PointerMoved(end));
    ui.step();
    assert_eq!(handle.snapshot(), after_filter);
    pointer_button(&mut ui, end, false);
    let after_envelope = handle.snapshot();
    let env = &after_envelope.patch("pad").unwrap().blocks()[2];
    assert!(env.value("attack").unwrap().as_f64().unwrap() > 0.005);
    assert_eq!(env.value("decay"), Some(json!(0.1)));
    assert_eq!(handle.status().undo_depth, history + 2);

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("edited.ffp");
    let path = file.to_str().unwrap();
    execute(&handle, "save", &[path]);
    execute(&handle, "undo", &[]);
    execute(&handle, "open", &[path, "--discard"]);
    assert_eq!(
        handle.snapshot().patch("pad").unwrap(),
        after_envelope.patch("pad").unwrap(),
    );
}

fn pointer_button(ui: &mut Harness<'_>, pos: Pos2, pressed: bool) {
    ui.event(Event::PointerMoved(pos));
    ui.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}
