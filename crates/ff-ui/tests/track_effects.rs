//! One track-effects chain is visible on both track kinds and uses live undo.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;
#[path = "../../ff-engine/tests/support/plugin.rs"]
mod plugin;

use std::{
    fs, thread,
    time::{Duration, Instant},
};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use ff_core::{EqBandKind, InsertEffect};
use patch::{execute, frame, press, session};
use serde_json::json;

#[test]
fn shared_chain_follows_track_selection_and_cli_order() {
    let handle = session();
    execute(&handle, "track add", &["Audio", "--audio"]);
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(1280.0, 760.0));
    press(&mut ui, Key::I);
    ui.get_by_label("Collapse EQ");
    add(&mut ui, "Add compressor");
    assert_chain_order(&ui, "EQ", "Compressor");
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 2);

    execute(&handle, "track insert move", &["t1", "i2", "1"]);
    ui.run();
    assert_chain_order(&ui, "Compressor", "EQ");
    ui.get_by_label("Move Compressor later").click();
    ui.run();
    assert_chain_order(&ui, "EQ", "Compressor");
    assert_eq!(handle.snapshot().tracks()[0].inserts()[1].id(), "i2");
    ui.get_by_label("Bypass Compressor").click();
    ui.run();
    assert!(handle.snapshot().tracks()[0].inserts()[1].bypassed());
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert!(!handle.snapshot().tracks()[0].inserts()[1].bypassed());

    press(&mut ui, Key::Escape);
    ui.get_by_label_contains("t2 Audio").click();
    ui.run();
    assert!(ui.query_by_label("Collapse Compressor").is_none());
    assert_eq!(ui.query_all_by_label_contains("Collapse ").count(), 0);
    add(&mut ui, "Add EQ");
    ui.get_by_label("Collapse EQ");
    assert_eq!(handle.snapshot().tracks()[1].inserts().len(), 1);
    ui.get_by_label("Remove EQ").click();
    ui.run();
    assert_eq!(handle.snapshot().tracks()[1].inserts(), []);
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 2);
}

fn add(ui: &mut Harness<'_>, label: &str) {
    ui.get_by_label("Add effect…").click();
    ui.run();
    ui.get_by_label(label).click();
    ui.run();
}

fn assert_chain_order(ui: &Harness<'_>, before: &str, after: &str) {
    let left = ui
        .get_by_label(format!("Collapse {before}").as_str())
        .rect();
    let right = ui.get_by_label(format!("Collapse {after}").as_str()).rect();
    assert!(left.right() < right.left());
}

#[test]
fn keyboard_adds_and_selects_a_clap_effect_and_undo_removes_it() {
    if !plugin::in_fixture("keyboard_adds_and_selects_a_clap_effect_and_undo_removes_it") {
        return;
    }
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();

    assert!(ui.get_by_label("Collapse EQ").is_focused());
    let add = "Add effect…";
    ui.get_by_label(add).focus();
    ui.run();
    press(&mut ui, Key::Enter);
    assert!(ui.get_by_label("Add EQ").is_focused());
    assert!(ui.query_by_label_contains("Fixture Synth").is_none());
    press(&mut ui, Key::Escape);
    assert!(ui.query_by_label("Fixture Effect").is_none());
    assert!(ui.get_by_label(add).is_focused());
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 1);

    press(&mut ui, Key::Enter);
    for _ in 0..3 {
        press(&mut ui, Key::ArrowDown);
    }
    assert!(ui.get_by_label("Fixture Endless Effect").is_focused());
    press(&mut ui, Key::ArrowUp);
    press(&mut ui, Key::Enter);
    ui.run();
    let project = handle.snapshot();
    let insert = &project.tracks()[0].inserts()[1];
    assert_eq!(insert.id(), "i2");
    let InsertEffect::Clap(sound) = insert.effect() else {
        panic!("expected a CLAP insert");
    };
    assert_eq!(sound.clap_id(), "ff.effect");
    assert!(
        !ui.get_by_label("Move Fixture Effect earlier")
            .accesskit_node()
            .is_disabled()
    );
    assert!(ui.get_by_label("Collapse Fixture Effect").is_focused());
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot().tracks()[0].inserts().len(), 1);
}

#[test]
fn installed_effect_shows_its_name_and_opens_the_insert_target() {
    if !plugin::in_fixture("installed_effect_shows_its_name_and_opens_the_insert_target") {
        return;
    }
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    add(&mut ui, "Fixture Effect");

    assert_chain_order(&ui, "EQ", "Fixture Effect");
    ui.get_by_label("Fixture Effect");
    ui.get_by_label("ff.effect");
    ui.get_by_label("Open editor").click();
    ui.run();
    // The session has no live audio, but the error must name the insert, not its track.
    ui.get_by_label_contains("i2: ");
    ui.get_by_label_contains("session with audio output");

    let power = ui.get_by_label("Bypass Fixture Effect");
    assert!(
        power.rect().right() < 940.0,
        "power clipped: {:?}",
        power.rect()
    );
    power.click();
    ui.run();
    ui.get_by_label("Enable Fixture Effect");
    ui.get_by_label("Move Fixture Effect earlier").click();
    ui.run();
    assert_chain_order(&ui, "Fixture Effect", "EQ");
    let project = handle.snapshot();
    let insert = &project.tracks()[0].inserts()[0];
    assert_eq!(insert.id(), "i2");
    assert!(insert.bypassed());
}

#[test]
fn missing_effect_shows_its_descriptor_and_guidance_without_an_editor() {
    let handle = session();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    handle.snapshot().save(&file).unwrap();
    let mut song: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    song["tracks"][0]["inserts"] = json!([
        {"id":"i1", "bypassed":false, "kind":"clap", "clap_id":"ff.fixture.missing"}
    ]);
    song["next_id"]["insert"] = json!(2);
    fs::write(&file, serde_json::to_vec(&song).unwrap()).unwrap();
    execute(&handle, "open", &[file.to_str().unwrap(), "--discard"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();

    ui.get_by_label("Collapse ff.fixture.missing");
    ui.get_by_label("ff.fixture.missing");
    ui.get_by_label("Install this CLAP plugin and restart Fast Forward to restore its sound.");
    ui.get_by_label(
        "Run plugin list --kind effect to find installed effects. Remove this insert or bypass it.",
    );
    assert!(ui.query_by_label("Open editor").is_none());
    ui.get_by_label("Remove ff.fixture.missing");
}

#[test]
fn bypass_still_targets_the_moved_insert() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    execute(&handle, "track insert add", &["t1", "compressor"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();

    ui.get_by_label("Move EQ later").click();
    ui.run();
    assert_chain_order(&ui, "Compressor", "EQ");
    ui.get_by_label("Bypass EQ").click();
    ui.run();

    let project = handle.snapshot();
    let inserts = project.tracks()[0].inserts();
    assert!(inserts[1].bypassed(), "the moved EQ is bypassed");
    assert!(!inserts[0].bypassed(), "the compressor is untouched");
}

#[test]
fn eq_drag_commits_frequency_and_gain_together_and_cancel_leaves_no_edit() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.set_size(vec2(320.0, 760.0));
    ui.step();
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    let label = "Band 2 point";
    let from = ui.get_by_label(label).rect().center();
    let end = from + vec2(25.0, -21.0);
    assert!(
        end.x < 320.0 && from.x >= 0.0,
        "drag clipped: {from:?} to {end:?}"
    );
    let original = handle.snapshot();
    let depth = handle.status().undo_depth;
    pointer(&mut ui, from, true);
    for pos in [from.lerp(end, 0.5), end] {
        ui.event(Event::PointerMoved(pos));
        ui.step();
        assert_eq!(handle.snapshot(), original);
    }
    pointer(&mut ui, end, false);
    let changed = handle.snapshot();
    let InsertEffect::Eq { bands } = changed.tracks()[0].inserts()[0].effect() else {
        panic!("expected the EQ insert");
    };
    let InsertEffect::Eq { bands: before } = original.tracks()[0].inserts()[0].effect() else {
        panic!("expected the EQ insert");
    };
    assert!(bands[1].frequency_hz > before[1].frequency_hz);
    assert!(bands[1].gain_db > 0.0);
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot(), original);
    ui.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    ui.run();
    assert_eq!(handle.snapshot(), changed);

    let from = ui.get_by_label(label).rect().center();
    pointer(&mut ui, from, true);
    ui.event(Event::PointerMoved(end + vec2(-40.0, 10.0)));
    ui.step();
    press(&mut ui, Key::Escape);
    pointer(&mut ui, end + vec2(-40.0, 10.0), false);
    assert_eq!(handle.snapshot(), changed);
    assert_eq!(handle.status().undo_depth, depth + 1);

    ui.get_by_label("Collapse EQ").click();
    ui.run();
    assert!(ui.query_by_label(label).is_none());
    assert!(ui.query_by_label("Q").is_none());
}

#[test]
fn eq_spectrum_reads_the_track_on_open_and_after_an_edit() {
    let handle = session();
    execute(&handle, "note add", &["t1", "A3", "0", "2"]);
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    let before = wait_for_spectrum(&mut ui, |value| value.starts_with("31 bands; strongest"));

    ui.get_by_label("Band 8").click();
    ui.run();
    ui.get_by_label("Band shape").click();
    ui.run();
    ui.get_by_label("High-pass").click();
    ui.run();
    wait_for_spectrum(&mut ui, |value| {
        value.starts_with("31 bands") && value != before
    });

    ui.get_by_label("Collapse EQ").click();
    ui.run();
    assert!(ui.query_by_label("Track spectrum").is_none());
    assert_eq!(
        handle.watched_eq(),
        None,
        "no-audio sessions have no live tap"
    );
    execute(&handle, "loop set", &["12", "16"]);
    execute(&handle, "loop on", &[]);
    ui.get_by_label("Expand EQ").click();
    wait_for_spectrum(&mut ui, |value| value == "31 bands; silent");
}

fn wait_for_spectrum(ui: &mut Harness<'_>, ready: impl Fn(&str) -> bool) -> String {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        ui.step();
        let value = ui
            .query_by_label("Track spectrum")
            .and_then(|node| node.value());
        if let Some(value) = value.filter(|value| ready(value)) {
            return value;
        }
        assert!(Instant::now() < until, "expected a fresh track spectrum");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn pass_band_tab_hides_gain_and_only_drags_frequency() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    for band in 1..=8 {
        ui.get_by_label(format!("Band {band}").as_str());
    }
    ui.get_by_label("Band 1").click();
    ui.run();
    ui.get_by_label("Band shape").click();
    ui.run();
    ui.get_by_label("High-pass").click();
    ui.run();
    ui.get_by_label("Frequency");
    assert!(ui.query_by_label("Gain").is_none());
    assert!(ui.query_by_label("Q").is_none());
    ui.get_by_label("Band slope").click();
    ui.run();
    ui.get_by_label("48 dB/oct").click();
    ui.run();

    let before = handle.snapshot();
    let InsertEffect::Eq { bands } = before.tracks()[0].inserts()[0].effect() else {
        panic!("expected the EQ insert");
    };
    assert_eq!(bands[0].kind, EqBandKind::HighPass { slope_db: 48 });
    assert_eq!(bands[0].gain_db.to_bits(), 0.0_f64.to_bits());

    let from = ui.get_by_label("Band 1 point").rect().center();
    for (offset, moves_frequency) in [(vec2(0.0, -21.0), false), (vec2(25.0, -21.0), true)] {
        let end = from + offset;
        pointer(&mut ui, from, true);
        ui.event(Event::PointerMoved(end));
        ui.step();
        pointer(&mut ui, end, false);
        let project = handle.snapshot();
        let InsertEffect::Eq { bands: after } = project.tracks()[0].inserts()[0].effect() else {
            panic!("expected the EQ insert");
        };
        assert_eq!(
            after[0].frequency_hz > bands[0].frequency_hz,
            moves_frequency
        );
        assert_eq!(after[0].gain_db.to_bits(), 0.0_f64.to_bits());
    }

    ui.get_by_label("Band 2").click();
    ui.run();
    ui.get_by_label("Gain");
    ui.get_by_label("Q");
    assert!(ui.query_by_label("Band slope").is_none());
}

#[test]
fn compressor_can_be_edited_by_keyboard_and_detector_choices_match_the_cli() {
    let handle = session();
    execute(&handle, "track add", &["Audio", "--audio"]);
    execute(&handle, "track insert add", &["t1", "compressor"]);
    let mut app = None;
    let parse_line = |line: &str| -> anyhow::Result<ff_engine::Request> {
        let words: Vec<_> = line.split_whitespace().collect();
        let spec = ff_core::registry()
            .iter()
            .filter(|spec| words.starts_with(&spec.name.split_whitespace().collect::<Vec<_>>()))
            .max_by_key(|spec| spec.name.len())
            .ok_or_else(|| anyhow::anyhow!("not a command"))?;
        let count = spec.name.split_whitespace().count();
        Ok(ff_core::Command::parse_text(spec.name, &words[count..])?.into())
    };
    let h = handle.clone();
    let mut ui = Harness::builder()
        .with_size(vec2(940.0, 760.0))
        .build_ui(move |ui| {
            let options = ff_ui::UiOptions {
                parse_line,
                controller: None,
            };
            app.get_or_insert_with(|| ff_ui::App::new(ui.ctx(), h.clone(), options))
                .show(ui);
        });
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    assert!(ui.get_by_label("Collapse Compressor").is_focused());
    let depth = handle.status().undo_depth;
    ui.get_by_label("Threshold").focus();
    ui.run();
    // Pressing Enter on a focused value pill opens the command prompt for exact entry.
    press(&mut ui, Key::Enter);
    ui.event(Event::Text("-27.5".into()));
    ui.step();
    assert_eq!(handle.status().undo_depth, depth);
    press(&mut ui, Key::Enter);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let typed = handle.snapshot();
    execute(&handle, "undo", &[]);
    execute(
        &handle,
        "track insert compressor",
        &["t1", "i1", "--threshold-db", "-27.5"],
    );
    assert_eq!(handle.snapshot(), typed);
    ui.run();

    // Committing the threshold releases the panel, so engage it again first.
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    ui.get_by_label("Detector source").focus();
    ui.run();
    press(&mut ui, Key::Enter);
    assert!(ui.query_by_label("t1").is_none());
    assert!(ui.get_by_label("Internal").is_focused());
    press(&mut ui, Key::Tab);
    assert!(ui.get_by_label("t2 · Audio").is_focused());
    press(&mut ui, Key::Enter);
    let sidechain = handle.snapshot();
    execute(&handle, "undo", &[]);
    execute(
        &handle,
        "track insert compressor",
        &["t1", "i1", "--detector", "t2"],
    );
    assert_eq!(handle.snapshot(), sidechain);
    assert_eq!(handle.status().undo_depth, depth + 2);

    ui.run();
    // Vertical drag on the Ratio value pill previews locally and commits once on release.
    let from = ui.get_by_label("Ratio").rect().center();
    let end = from + vec2(0.0, -36.0);
    pointer(&mut ui, from, true);
    for pos in [from.lerp(end, 0.5), end] {
        ui.event(Event::PointerMoved(pos));
        ui.step();
        assert_eq!(handle.snapshot(), sidechain);
    }
    pointer(&mut ui, end, false);
    assert_ne!(handle.snapshot(), sidechain);
    assert_eq!(handle.status().undo_depth, depth + 3);
}

#[test]
fn secondary_drag_on_ratio_does_not_edit_the_compressor() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "compressor"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    let original = handle.snapshot();
    let depth = handle.status().undo_depth;
    let from = ui.get_by_label("Ratio").rect().center();
    let end = from + vec2(36.0, 0.0);
    pointer_button(&mut ui, from, PointerButton::Secondary, true);
    for pos in [from.lerp(end, 0.5), end] {
        ui.event(Event::PointerMoved(pos));
        ui.step();
        assert_eq!(handle.status().undo_depth, depth);
        assert_eq!(handle.snapshot(), original);
    }
    pointer_button(&mut ui, end, PointerButton::Secondary, false);
    assert_eq!(handle.status().undo_depth, depth);
    assert_eq!(handle.snapshot(), original);
}

fn pointer(ui: &mut Harness<'_>, pos: Pos2, pressed: bool) {
    pointer_button(ui, pos, PointerButton::Primary, pressed);
}

fn pointer_button(ui: &mut Harness<'_>, pos: Pos2, button: PointerButton, pressed: bool) {
    ui.event(Event::PointerMoved(pos));
    ui.event(Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}
