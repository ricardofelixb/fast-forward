//! The patch panel reads the selected track and its live patch from the session.
#![forbid(unsafe_code)]

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/patch.rs"]
mod patch;

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Shape,
    TouchPhase, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use patch::{execute, frame, press, session};
use serde_json::json;

home::test_in_temporary_home!(rack_edits_keep_notes_and_use_the_same_panel_for_keys_and_clicks {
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
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("home-kit"));
    assert_eq!(handle.status().undo_depth, history + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().kits(), []);
    ui.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("home-kit"));

    ui.get_by_label("Assign kit").click();
    ui.run();
    ui.get_by_label_contains("drums (factory)").click();
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:drums"));
    ui.get_by_label_contains("Play:");
    press(&mut ui, Key::ArrowRight);
    assert!(ui.query_by_label_contains("block set").is_none());
    press(&mut ui, Key::P);
    ui.get_by_label_contains("Playing factory:drums");
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains("Copy factory kit");
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::Tab);
    ui.get_by_label("> wave: sine");
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label_contains("Copy factory kit");
    press(&mut ui, Key::Escape);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:drums"));

    let history = handle.status().undo_depth;
    ui.get_by_label("Copy kit").click();
    ui.run();
    submit(&mut ui, "my-studio");
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("my-studio"));
    assert_eq!(handle.status().undo_depth, history + 1);
    grow_drawer(&mut ui, 16);
    ui.get_by_label("Replace pad").click();
    ui.run_steps(8);
    assert!(ui.query_by_label_contains("drums (factory)").is_none());
    ui.get_by_label("> * kick (factory)").hover();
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
    assert_eq!(after.tracks()[0].patch(), Some("my-studio"));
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
});

home::test_in_temporary_home!(pad_sound_editor_follows_selection_and_edits_the_target_patch {
    let handle = session();
    execute(&handle, "patch new", &["kick-edit", "--from", "init"]);
    execute(&handle, "patch new", &["rim-edit"]);
    execute(&handle, "block add", &["rim-edit", "amp"]);
    execute(&handle, "kit new", &["my-kit"]);
    execute(&handle, "kit pad set", &["my-kit", "36", "kick-edit"]);
    execute(&handle, "kit pad set", &["my-kit", "37", "rim-edit"]);
    execute(&handle, "track patch", &["t1", "my-kit"]);
    let dir = tempfile::tempdir().unwrap();
    execute(&handle, "save", &[dir.path().join("kit.ffp").to_str().unwrap()]);
    assert!(!handle.status().dirty);
    let before = handle.snapshot();
    let history = handle.status().undo_depth;
    let mut ui = frame(&handle);
    for key in [Key::I, Key::Tab] {
        press(&mut ui, key);
    }
    ui.get_by_label("osc1 osc");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("amp1 amp");
    assert!(ui.query_by_label("osc1 osc").is_none());
    press(&mut ui, Key::ArrowUp);
    press(&mut ui, Key::Tab);
    ui.get_by_label("> wave: saw");
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label("> wave: sine");
    let after = handle.snapshot();
    assert_eq!(after.patch("kick-edit").unwrap().blocks()[0].value("wave"), Some(json!("sine")));
    assert_eq!(after.patch("rim-edit").unwrap(), before.patch("rim-edit").unwrap());
    assert_eq!(after.kits(), before.kits());
    assert!(handle.status().dirty);
    assert_eq!(handle.status().undo_depth, history + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, history);
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains("Target patch for MIDI 36");
});

home::test_in_temporary_home!(pad_sound_factory_edit_copies_and_retargets_only_the_selected_pad {
    let handle = session();
    execute(&handle, "kit new", &["my-kit"]);
    execute(&handle, "kit pad set", &["my-kit", "36", "factory:init", "--pitch", "48", "--label", "Kick"]);
    execute(&handle, "kit pad set", &["my-kit", "37", "factory:init"]);
    execute(&handle, "track patch", &["t1", "my-kit"]);
    let before = handle.snapshot();
    let history = handle.status().undo_depth;
    let mut ui = frame(&handle);
    for key in [Key::I, Key::Tab, Key::Tab] {
        press(&mut ui, key);
    }
    press(&mut ui, Key::ArrowRight);
    ui.get_by_label_contains("copies it to init-1");
    assert_eq!(handle.snapshot(), before);
    press(&mut ui, Key::Escape);
    assert_eq!(handle.snapshot(), before);
    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::Y);
    let after = handle.snapshot();
    assert_eq!(after.tracks()[0].patch(), Some("my-kit"));
    assert_eq!(after.kits()[0].pads()[0].patch, "init-1");
    assert_eq!(after.kits()[0].pads()[0].pitch, before.kits()[0].pads()[0].pitch);
    assert_eq!(after.kits()[0].pads()[0].label, "Kick");
    assert_eq!(after.kits()[0].pads()[1], before.kits()[0].pads()[1]);
    assert_eq!(after.patch("init-1").unwrap().blocks()[0].value("wave"), Some(json!("sine")));
    assert_eq!(handle.status().undo_depth, history + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before);
});

fn submit(ui: &mut Harness<'_>, text: &str) {
    ui.input_mut().events.push(Event::Text(text.into()));
    press(ui, Key::Enter);
    ui.run();
}

#[test]
fn panel_lists_the_catalog_and_follows_external_edits_and_track_changes() {
    let handle = session();
    execute(&handle, "patch new", &["mypad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    execute(
        &handle,
        "cable add",
        &["mypad", "note.vel", "filter1.cutoff", "--amount", "12"],
    );
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    assert!(ui.query_by_label("Routing").is_none());
    press(&mut ui, Key::I);
    ui.get_by_label("mypad");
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
        &["mypad", "filter1.cutoff", "2000"],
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
fn a_long_sampler_path_wraps_inside_the_instrument_card() {
    let handle = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("samples.ffp");
    let reference = format!("{}/final-take.wav", "very-long-session-name-".repeat(7));
    let sample = dir.path().join(&reference);
    std::fs::create_dir(sample.parent().unwrap()).unwrap();
    std::fs::write(
        &sample,
        include_bytes!("../../ff-engine/tests/fixtures/tone-mono.wav"),
    )
    .unwrap();
    execute(&handle, "save", &[file.to_str().unwrap()]);
    execute(&handle, "patch new", &["sampled"]);
    execute(&handle, "block add", &["sampled", "sampler"]);
    execute(
        &handle,
        "sample set",
        &["sampled", "sampler1", sample.to_str().unwrap()],
    );
    execute(&handle, "track patch", &["t1", "sampled"]);

    let mut ui = frame(&handle);
    ui.set_size(vec2(320.0, 760.0));
    press(&mut ui, Key::I);
    grow_drawer(&mut ui, 16);
    ui.run();
    let (clip, text) = ui
        .output()
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            Shape::Text(text) if text.galley.text().trim() == format!("sample: {reference}") => {
                Some((item.clip_rect, text))
            }
            _ => None,
        })
        .unwrap();
    assert!(text.galley.rows.len() > 1, "the sample path did not wrap");
    assert!(clip.contains_rect(text.galley.mesh_bounds.translate(text.pos.to_vec2())));
}

#[test]
fn narrow_inspector_graphs_share_edits_with_keyboard_undo_and_reopen() {
    let handle = session();
    execute(&handle, "patch new", &["mypad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "mypad"]);
    execute(&handle, "block set", &["mypad", "filter1.cutoff", "2000"]);
    execute(&handle, "block set", &["mypad", "osc1.wave", "triangle"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(320.0, 760.0));
    ui.step();
    press(&mut ui, Key::I);
    grow_drawer(&mut ui, 16);
    ui.run();
    let depth = handle.status().undo_depth;
    let plot = ui.get_by_label("Oscillator waveform").rect().center();
    pointer_button(&mut ui, plot, true);
    pointer_button(&mut ui, plot, false);
    ui.run();
    assert_eq!(
        handle.snapshot().patch("mypad").unwrap().blocks()[0].value("wave"),
        Some(json!("saw"))
    );
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.get_by_label("sine").click();
    ui.run();
    let base = handle.snapshot();
    assert_eq!(
        base.patch("mypad").unwrap().blocks()[0].value("wave"),
        Some(json!("sine"))
    );
    press(&mut ui, Key::ArrowRight);
    let before_drag = handle.snapshot();
    assert_eq!(
        before_drag.patch("mypad").unwrap().blocks()[0].value("wave"),
        Some(json!("square"))
    );
    let history = handle.status().undo_depth;

    let graph = ui.get_by_label("Filter response").rect();
    assert!(graph.left() > 0.0 && graph.right() <= 320.0);
    let start = graph.center();
    let end = start + vec2(-graph.width() * 0.2, -graph.height() * 0.25);
    pointer_button(&mut ui, start, true);
    ui.event(Event::PointerMoved(end));
    ui.step();
    assert_eq!(handle.snapshot(), before_drag);
    assert!(ui.query_by_label_contains("cutoff: 2000 Hz").is_none());
    pointer_button(&mut ui, end, false);

    let after_filter = handle.snapshot();
    let filter = &after_filter.patch("mypad").unwrap().blocks()[1];
    assert!(filter.value("cutoff").unwrap().as_f64().unwrap() < 2000.0);
    assert!(filter.value("resonance").unwrap().as_f64().unwrap() > 0.1);
    assert_eq!(handle.status().undo_depth, history + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before_drag);
    execute(&handle, "redo", &[]);
    assert_eq!(handle.snapshot(), after_filter);
    ui.run();
    scroll_down(&mut ui, graph.center(), -240.0);

    for (label, param, delta) in [
        ("Attack handle", "attack", vec2(24.0, 0.0)),
        ("Decay handle", "decay", vec2(14.0, 0.0)),
        ("Sustain handle", "sustain", vec2(0.0, -10.0)),
        ("Release handle", "release", vec2(10.0, 0.0)),
    ] {
        ui.run();
        let before = handle.snapshot();
        let depth = handle.status().undo_depth;
        let start = ui.get_by_label(label).rect().center();
        let end = start + delta;
        pointer_button(&mut ui, start, true);
        ui.event(Event::PointerMoved(end));
        ui.step();
        assert_eq!(handle.snapshot(), before);
        pointer_button(&mut ui, end, false);
        let after = handle.snapshot();
        let old = &before.patch("mypad").unwrap().blocks()[2];
        let new = &after.patch("mypad").unwrap().blocks()[2];
        for name in ["attack", "decay", "sustain", "release"] {
            if name == param {
                assert!(
                    new.value(name).unwrap().as_f64().unwrap()
                        > old.value(name).unwrap().as_f64().unwrap()
                );
            } else {
                assert_eq!(new.value(name), old.value(name));
            }
        }
        assert_eq!(handle.status().undo_depth, depth + 1);
    }
    let after_envelope = handle.snapshot();

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("edited.ffp");
    let path = file.to_str().unwrap();
    execute(&handle, "save", &[path]);
    execute(&handle, "undo", &[]);
    execute(&handle, "open", &[path, "--discard"]);
    assert_eq!(
        handle.snapshot().patch("mypad").unwrap(),
        after_envelope.patch("mypad").unwrap(),
    );
}

#[test]
fn empty_audio_track_has_no_clip_or_instrument_controls() {
    let handle = session();
    execute(&handle, "track add", &["Audio", "--audio"]);
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::I);
    ui.run();
    ui.get_by_label("Add effect…");
    assert!(ui.query_by_label("Collapse Instrument").is_none());
    for label in ["Oscillator waveform", "Routing", "New kit"] {
        assert!(ui.query_by_label(label).is_none(), "unexpected {label}");
    }
    ui.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    ui.run();
    ui.get_by_label("No audio clip selected");
    for label in ["Oscillator waveform", "Routing", "New kit", "Gain"] {
        assert!(ui.query_by_label(label).is_none(), "unexpected {label}");
    }
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, depth);
}

#[test]
fn factory_filter_drag_can_be_cancelled_or_copied_in_one_step() {
    let handle = session();
    execute(&handle, "track add", &[]);
    let before = handle.snapshot();
    let history = handle.status().undo_depth;
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    grow_drawer(&mut ui, 16);
    ui.run();
    let graph = ui.get_by_label("Filter response").rect();
    let start = graph.center();
    let end = start + vec2(-40.0, -15.0);
    pointer_button(&mut ui, start, true);
    ui.event(Event::PointerMoved(end));
    ui.step();
    press(&mut ui, Key::Escape);
    pointer_button(&mut ui, end, false);
    ui.run();
    assert!(ui.query_by_label_contains("copies it").is_none());
    assert_eq!(handle.snapshot(), before);

    pointer_button(&mut ui, start, true);
    ui.event(Event::PointerMoved(end));
    ui.step();
    pointer_button(&mut ui, end, false);
    ui.run();
    ui.get_by_label_contains("copies it");
    assert_eq!(handle.snapshot(), before);
    press(&mut ui, Key::Y);
    let after = handle.snapshot();
    assert_eq!(after.tracks()[1].patch(), before.tracks()[1].patch());
    assert_eq!(after.patch("init").unwrap(), before.patch("init").unwrap());
    let filter = &after
        .patch(after.tracks()[0].patch().unwrap())
        .unwrap()
        .blocks()[1];
    assert!(filter.value("cutoff").unwrap().as_f64().unwrap() < 20_000.0);
    assert!(filter.value("resonance").unwrap().as_f64().unwrap() > 0.1);
    assert_eq!(handle.status().undo_depth, history + 1);
    execute(&handle, "undo", &[]);
    assert_eq!(handle.snapshot(), before);
}

#[test]
fn envelope_reports_playing_notes_only_for_the_audible_selected_track() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "note add", &["t1", "C4", "0", "16"]);
    execute(&handle, "loop set", &["0", "16"]);
    execute(&handle, "loop on", &[]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    ui.get_by_label("IDLE");
    execute(&handle, "play", &[]);
    ui.step();
    ui.get_by_label("NOTE");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("IDLE");
    press(&mut ui, Key::ArrowUp);
    ui.get_by_label("NOTE");
    execute(&handle, "clip mute", &["c1", "on"]);
    ui.step();
    ui.get_by_label("IDLE");
    execute(&handle, "clip mute", &["c1", "off"]);
    ui.step();
    ui.get_by_label("NOTE");
    execute(&handle, "track mute", &["t1"]);
    ui.step();
    ui.get_by_label("IDLE");
    execute(&handle, "track mute", &["t1"]);
    execute(&handle, "stop", &[]);
    ui.step();
    ui.get_by_label("IDLE");
}

fn grow_drawer(ui: &mut Harness<'_>, steps: usize) {
    for _ in 0..steps {
        ui.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
        ui.step();
    }
}

fn scroll_down(ui: &mut Harness<'_>, at: Pos2, dy: f32) {
    ui.hover_at(at);
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    ui.run_steps(4);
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
