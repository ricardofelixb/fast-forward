//! Mixer shortcuts edit the live session through the same undo history as commands.
#![forbid(unsafe_code)]

use egui::{Key, Modifiers, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{BlockKind, Command};
use ff_engine::{Session, SessionHandle, audio::AudioOptions};
use ff_ui::{App, UiOptions, shortcut_commands};

fn mixer(size: f32) -> (SessionHandle, Harness<'static, Option<App>>) {
    mixer_with_tracks(size, &[&["Lead"], &["Bass"]])
}

fn mixer_with_tracks(
    size: f32,
    tracks: &[&[&str]],
) -> (SessionHandle, Harness<'static, Option<App>>) {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("device-free session starts");
    for (name, args) in tracks
        .iter()
        .map(|&args| ("track add", args))
        .chain([("return add", &["Verb", "--effect", "reverb"][..])])
    {
        let cmd = Command::parse_text(name, args).expect("valid fixture command");
        handle
            .execute(cmd.into())
            .result
            .expect("fixture command succeeds");
    }
    let live = handle.clone();
    let mut ui = Harness::builder()
        .with_size(vec2(size, 600.0))
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                let options = UiOptions {
                    parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                    controller: None,
                };
                app.get_or_insert_with(|| App::new(ui.ctx(), live.clone(), options))
                    .show(ui);
            },
            None,
        );
    ui.key_press(Key::X);
    ui.step();
    (handle, ui)
}

fn press(ui: &mut Harness<'_, Option<App>>, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn held(ui: &mut Harness<'_, Option<App>>, key: Key) {
    ui.key_down(key);
    ui.step();
    ui.key_down(key);
    ui.step();
    ui.key_up(key);
    ui.step();
}

#[test]
fn selects_and_edits_an_audio_strip_without_arming_it() {
    let (handle, mut ui) = mixer_with_tracks(940.0, &[&["Lead"], &["Drums", "--audio"], &["Bass"]]);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert!(ui.query_by_label_contains("is an audio track").is_none());
    press(&mut ui, Key::Minus);
    assert!((handle.snapshot().tracks()[1].volume_db() + 1.0).abs() < f64::EPSILON);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(handle.status().armed.as_deref(), Some("t3"));
}

#[test]
fn edits_track_volume_pan_and_sends_and_undoes_a_fader_step() {
    let (handle, mut ui) = mixer(940.0);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::Minus);
    assert!((handle.snapshot().tracks()[1].volume_db() + 1.0).abs() < f64::EPSILON);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Z);
    ui.step();
    assert!(handle.snapshot().tracks()[1].volume_db().abs() < f64::EPSILON);

    press(&mut ui, Key::ArrowDown);
    held(&mut ui, Key::Equals);
    assert!((handle.snapshot().tracks()[1].pan() - 0.2).abs() < f64::EPSILON);
    press(&mut ui, Key::Num0);
    assert!(handle.snapshot().tracks()[1].pan().abs() < f64::EPSILON);

    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::Equals);
    assert!((handle.snapshot().tracks()[1].sends()[0].level_db() + 12.0).abs() < f64::EPSILON);
    press(&mut ui, Key::Minus);
    assert!((handle.snapshot().tracks()[1].sends()[0].level_db() + 13.0).abs() < f64::EPSILON);
    press(&mut ui, Key::Num0);
    assert_eq!(handle.snapshot().tracks()[1].sends(), []);
    press(&mut ui, Key::Num0);
    ui.get_by_label_contains("no send from t2 to r1.");
}

#[test]
fn steps_pan_exactly_to_both_ends_of_its_range() {
    let (handle, mut ui) = mixer(940.0);
    press(&mut ui, Key::ArrowDown);
    for _ in 0..10 {
        press(&mut ui, Key::Equals);
    }
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        1.0_f64.to_bits()
    );
    for _ in 0..20 {
        press(&mut ui, Key::Minus);
    }
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        (-1.0_f64).to_bits()
    );
}

#[test]
fn steps_off_grid_values_to_the_nearest_end_stop() {
    let (handle, mut ui) = mixer(940.0);
    for (name, args) in [
        ("track volume", &["t1", "5.5"][..]),
        ("track pan", &["t1", "0.95"]),
        ("send set", &["t1", "r1", "5.5"]),
    ] {
        let command = Command::parse_text(name, args).unwrap();
        handle.execute(command.into()).result.unwrap();
    }
    let base = handle.status().undo_depth;
    for key in [
        Key::Equals,
        Key::ArrowDown,
        Key::Equals,
        Key::ArrowDown,
        Key::Equals,
    ] {
        press(&mut ui, key);
    }
    let snapshot = handle.snapshot();
    let track = &snapshot.tracks()[0];
    assert_eq!(track.volume_db().to_bits(), 6.0_f64.to_bits());
    assert_eq!(track.pan().to_bits(), 1.0_f64.to_bits());
    assert_eq!(track.sends()[0].level_db().to_bits(), 6.0_f64.to_bits());
    assert_eq!(handle.status().undo_depth, base + 3);
}

#[test]
fn toggles_mute_solo_and_limiter() {
    let (handle, mut ui) = mixer(330.0);
    let master = ui.get_by_label("master").rect();
    held(&mut ui, Key::M);
    assert!(handle.snapshot().tracks()[0].muted());
    press(&mut ui, Key::S);
    assert!(handle.snapshot().tracks()[0].soloed());
    held(&mut ui, Key::ArrowRight);
    ui.get_by_label("r1");
    press(&mut ui, Key::M);
    assert!(handle.snapshot().returns()[0].muted());
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::Minus);
    assert!((handle.snapshot().returns()[0].volume_db() + 1.0).abs() < f64::EPSILON);
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::Equals);
    assert!((handle.snapshot().returns()[0].pan() - 0.1).abs() < f64::EPSILON);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(ui.get_by_label("master").rect(), master);
    press(&mut ui, Key::M);
    press(&mut ui, Key::S);
    assert!(handle.snapshot().returns()[0].muted());
    assert!(handle.snapshot().tracks()[0].soloed());
    press(&mut ui, Key::ArrowUp);
    press(&mut ui, Key::Minus);
    assert!((handle.snapshot().master().volume_db + 1.0).abs() < f64::EPSILON);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::L);
    ui.step();
    assert!(!handle.snapshot().master().limiter);
    press(&mut ui, Key::ArrowDown);
    press(&mut ui, Key::Equals);
    ui.get_by_label("Drive 1.0");
    assert_eq!(
        handle.snapshot().master().limiter_gain_db.to_bits(),
        1.0_f64.to_bits()
    );
    assert!(!handle.snapshot().master().limiter);
    press(&mut ui, Key::Num0);
    assert_eq!(
        handle.snapshot().master().limiter_gain_db.to_bits(),
        0.0_f64.to_bits()
    );
    press(&mut ui, Key::L);
    assert!(handle.snapshot().loop_region().enabled());
    assert!(!handle.snapshot().master().limiter);
}

#[test]
fn adds_tracks_with_a_and_returns_with_shift_r() {
    let (handle, mut ui) = mixer(940.0);
    press(&mut ui, Key::A);
    assert_eq!(handle.snapshot().tracks().len(), 3);
    assert_eq!(handle.snapshot().returns().len(), 1);

    ui.key_press_modifiers(Modifiers::SHIFT, Key::R);
    ui.step();
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.tracks().len(), 3);
    assert_eq!(snapshot.returns().len(), 2);
    assert_eq!(snapshot.returns()[1].id(), "r2");
    assert_eq!(
        snapshot.returns()[1].effects()[0].block().unwrap().kind(),
        BlockKind::Reverb
    );
    assert!(!handle.status().recording);

    press(&mut ui, Key::R);
    assert!(handle.status().recording);
    assert_eq!(handle.snapshot().returns().len(), 2);

    press(&mut ui, Key::X);
    press(&mut ui, Key::A);
    assert_eq!(handle.snapshot().tracks().len(), 4);
}

#[test]
fn delete_and_backspace_remove_the_selected_strip_except_master() {
    for key in [Key::Delete, Key::Backspace] {
        let (handle, mut ui) = mixer_with_tracks(940.0, &[&["Lead"], &["Drums", "--audio"]]);
        for _ in 0..3 {
            press(&mut ui, Key::ArrowRight);
        }
        let revision = handle.status().revision;
        press(&mut ui, key);
        assert_eq!(handle.status().revision, revision);

        press(&mut ui, Key::ArrowLeft);
        assert_eq!(handle.snapshot().returns()[0].id(), "r1");
        press(&mut ui, key);
        assert_eq!(handle.snapshot().returns(), []);
        assert_eq!(handle.snapshot().tracks().len(), 2);

        press(&mut ui, Key::ArrowRight);
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
        press(&mut ui, key);
        let snapshot = handle.snapshot();
        assert_eq!(snapshot.tracks().len(), 1);
        assert_eq!(snapshot.tracks()[0].id(), "t1");
    }
}

#[test]
fn mixer_shortcuts_are_covered_by_the_registry_contract() {
    let commands: Vec<_> = shortcut_commands().collect();
    for name in [
        "track arm",
        "track volume",
        "track pan",
        "return volume",
        "return pan",
        "master volume",
        "send set",
        "send remove",
        "track mute",
        "return mute",
        "track solo",
        "master limiter",
        "return add",
        "return remove",
    ] {
        assert!(commands.contains(&name), "{name}");
    }
}
