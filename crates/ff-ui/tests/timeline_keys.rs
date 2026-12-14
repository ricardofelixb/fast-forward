//! Arrangement shortcuts against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests use the window fixture, not the piano roll's notes"
)]
mod roll;

use egui::{Key, Modifiers, Role};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::Ticks;
use ff_engine::SessionHandle;
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key, modifiers: Modifiers) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn press_together(ui: &mut Window, keys: &[Key], modifiers: Modifiers) {
    for &key in keys {
        for pressed in [true, false] {
            ui.input_mut().events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }
    ui.step();
}

fn arrangement() -> (SessionHandle, Window) {
    let handle = session();
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab, Modifiers::NONE);
    (handle, ui)
}

#[test]
fn audio_bindings_do_not_intercept_note_track_shortcuts() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::ArrowRight, Modifiers::ALT | Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, base);
    press(&mut ui, Key::ArrowRight, Modifiers::ALT);
    assert_eq!(
        handle
            .snapshot()
            .clip("c1")
            .unwrap()
            .1
            .length()
            .beats()
            .to_bits(),
        8.0_f64.to_bits()
    );
    press(&mut ui, Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::BAR);

    press(&mut ui, Key::A, Modifiers::NONE);
    assert_eq!(
        handle.snapshot().tracks().last().unwrap().kind(),
        ff_core::TrackKind::Notes
    );
    for name in [
        "track add",
        "audio import",
        "audio gain",
        "audio offset",
        "clip move",
        "clip length",
    ] {
        assert!(
            ff_ui::shortcut_commands().any(|command| command == name),
            "{name}"
        );
    }
}

#[test]
fn fade_shortcuts_prefill_only_for_audio_clips() {
    let dir = tempfile::tempdir().unwrap();
    let handle = session();
    execute(
        &handle,
        "save",
        &[dir.path().join("song.ffp").to_str().unwrap()],
    );
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::Tab, Modifiers::NONE);
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        press(&mut ui, Key::F, modifiers);
        assert!(ui.query(By::new().role(Role::TextInput)).is_none());
    }

    press(&mut ui, Key::A, Modifiers::SHIFT);
    execute(
        &handle,
        "audio import",
        &[
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../ff-engine/tests/fixtures/tone-stereo.flac"
            ),
            "--track",
            "t2",
        ],
    );
    for (modifiers, command, text) in [
        (
            Modifiers::NONE,
            "audio fade",
            "audio fade c2 --in 0 --out 0 --curve equal_power",
        ),
        (Modifiers::SHIFT, "audio crossfade", "audio crossfade c2 0"),
    ] {
        press(&mut ui, Key::F, modifiers);
        ui.get(By::new().role(Role::TextInput).value(text));
        press(&mut ui, Key::Escape, Modifiers::NONE);
        assert!(ff_ui::shortcut_commands().any(|name| name == command));
    }
}

#[test]
fn enter_on_an_empty_bar_adds_a_clip_and_immediately_focuses_its_roll() {
    let (handle, mut ui) = arrangement();
    let base = handle.status().undo_depth;
    press(&mut ui, Key::Enter, Modifiers::NONE);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t1");
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(clip.length(), Ticks::BAR);
    ui.get_by_label("bar 1  c1");

    assert_eq!(handle.status().undo_depth, base + 1);
    press(&mut ui, Key::Enter, Modifiers::NONE);
    let project = handle.snapshot();
    assert_eq!(project.tracks()[0].clips().len(), 1);
    assert_eq!(project.clip("c1").unwrap().1.notes().len(), 1);
}

home::test_in_temporary_home!(escape_closes_the_roll_and_returns_to_the_same_clip_in_the_arrangement {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "note add", &["t1", "E4", "4", "1", "--vel", "127"]);
    press(&mut ui, Key::ArrowRight, Modifiers::NONE);
    press(&mut ui, Key::Enter, Modifiers::NONE);
    assert_eq!(roll::notes_painted(&ui).count(), 1);

    for modal in [Key::Questionmark, Key::Colon, Key::B] {
        press(&mut ui, modal, Modifiers::NONE);
        press(&mut ui, Key::Escape, Modifiers::NONE);
        assert_eq!(roll::notes_painted(&ui).count(), 1);
    }
    press(&mut ui, Key::Escape, Modifiers::NONE);
    assert_eq!(roll::notes_painted(&ui).count(), 0);
    ui.get_by_label("bar 2  c2");
    press(&mut ui, Key::Delete, Modifiers::NONE);
    let project = handle.snapshot();
    assert!(project.clip("c1").is_ok());
    assert!(project.clip("c2").is_err());
});

#[test]
fn holding_enter_on_a_clip_focuses_the_roll_without_editing() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;

    ui.key_down(Key::Enter);
    ui.step();
    for _ in 0..2 {
        ui.event(egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        });
        ui.step();
    }
    ui.key_up(Key::Enter);
    ui.step();

    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 0);
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn delete_queued_with_timeline_enter_cannot_remove_a_track() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    press_together(&mut ui, &[Key::Enter, Key::Delete], Modifiers::NONE);
    let project = handle.snapshot();
    assert_eq!(project.tracks().len(), 2);
    assert!(project.clip("c1").is_ok());
    press(&mut ui, Key::Enter, Modifiers::NONE);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 1);
}

#[test]
fn timeline_delete_and_backspace_remove_only_clips() {
    let (handle, mut ui) = arrangement();
    let base = handle.status().undo_depth;
    ui.key_press(Key::ArrowRight);
    ui.key_press(Key::ArrowRight);
    press(&mut ui, Key::Enter, Modifiers::NONE);
    assert_eq!(
        handle.snapshot().clip("c1").unwrap().1.start(),
        Ticks::try_from(8.0).unwrap()
    );
    ui.get_by_label("bar 3  c1");
    press(&mut ui, Key::Escape, Modifiers::NONE);

    for key in [Key::Delete, Key::Backspace] {
        press(&mut ui, key, Modifiers::NONE);
        assert_eq!(handle.snapshot().tracks()[0].clips(), []);
        ui.get_by_label("bar 3");
        press(&mut ui, key, Modifiers::NONE);
        assert_eq!(handle.snapshot().tracks().len(), 2);
        assert_eq!(handle.status().undo_depth, base + 2);
        press(&mut ui, Key::Z, Modifiers::CTRL);
        ui.get_by_label("bar 3  c1");
    }
    press(&mut ui, Key::Z, Modifiers::CTRL | Modifiers::SHIFT);
    ui.get_by_label("bar 3");
    press(&mut ui, Key::Tab, Modifiers::NONE);
    press(&mut ui, Key::Delete, Modifiers::NONE);
    assert_eq!(handle.snapshot().tracks()[0].name(), "t2");
    assert_eq!(handle.snapshot().tracks()[0].id(), "t1");
    assert_eq!(handle.snapshot().tracks().len(), 1);
}

#[test]
fn enter_shows_a_refused_add_without_moving_the_cursor() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "2", "4"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::Enter, Modifiers::NONE);
    ui.get_by_label_contains("would overlap c1");
    ui.get_by_label("bar 1");
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 1);
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn horizontal_moves_follow_the_clip_and_stop_at_beat_zero() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::ArrowRight, Modifiers::SHIFT);
    let project = handle.snapshot();
    let (_, clip) = project.clip("c1").unwrap();
    assert_eq!(clip.start(), Ticks::BAR);
    assert_eq!(clip.end(), Ticks::try_from(8.0).unwrap());
    ui.get_by_label("bar 2  c1");
    for _ in 0..2 {
        press(&mut ui, Key::ArrowLeft, Modifiers::SHIFT);
    }
    ui.get_by_label("bar 1  c1");
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.start(), Ticks::ZERO);
    assert_eq!(handle.status().undo_depth, base + 2);
}

#[test]
fn refused_moves_leave_the_clip_cursor_and_armed_track_in_place() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "clip add", &["t2", "0", "4"]);
    let base = handle.status().undo_depth;
    for (key, blocking) in [(Key::ArrowRight, "c2"), (Key::ArrowDown, "c3")] {
        press(&mut ui, key, Modifiers::SHIFT);
        let project = handle.snapshot();
        let (track, clip) = project.clip("c1").unwrap();
        assert_eq!(track.id(), "t1");
        assert_eq!(clip.start(), Ticks::ZERO);
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));
        assert_eq!(handle.status().undo_depth, base);
        ui.get_by_label("bar 1  c1");
        ui.get_by_label_contains(&format!("clip c1 would overlap {blocking}"));
    }
}

#[test]
fn vertical_moves_arm_the_neighbor_and_undo_in_one_step() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, base);
    press(&mut ui, Key::ArrowDown, Modifiers::SHIFT);
    let project = handle.snapshot();
    let (track, clip) = project.clip("c1").unwrap();
    assert_eq!(track.id(), "t2");
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    ui.get_by_label("bar 1  c1");
    press(&mut ui, Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(handle.status().undo_depth, base + 1);
    press(&mut ui, Key::Z, Modifiers::CTRL);
    assert_eq!(handle.snapshot().clip("c1").unwrap().0.id(), "t1");
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn repeated_copies_follow_the_latest_clip_and_use_new_note_ids() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    execute(&handle, "note add", &["t1", "E4", "2", "1"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::D, Modifiers::CTRL);
    ui.get_by_label("bar 2  c2");
    press_together(&mut ui, &[Key::D, Key::D], Modifiers::CTRL);
    ui.get_by_label("bar 4  c4");
    let project = handle.snapshot();
    let clips = project.tracks()[0].clips();
    assert_eq!(clips.len(), 4);
    let mut ids = std::collections::BTreeSet::new();
    for (clip, beat) in clips.iter().zip([0.0, 4.0, 8.0, 12.0]) {
        assert_eq!(clip.start(), Ticks::try_from(beat).unwrap());
        assert_eq!(clip.notes().len(), 2);
        for (note, offset) in clip.notes().iter().zip([0.0, 2.0]) {
            assert_eq!(note.start(), Ticks::try_from(beat + offset).unwrap());
            assert!(ids.insert(note.id()));
        }
    }
    assert_eq!(handle.status().undo_depth, base + 3);
}

#[test]
fn copying_off_grid_repeats_follows_the_first_bar_start_inside_the_copy() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "5"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    press(&mut ui, Key::D, Modifiers::CTRL);
    let project = handle.snapshot();
    let (_, copy) = project.clip("c2").unwrap();
    assert_eq!(copy.start(), Ticks::try_from(10.0).unwrap());
    assert_eq!(copy.loops(), 2);
    ui.get_by_label("bar 4  c2 ×2");
}

#[test]
fn resize_moves_by_a_bar_and_cannot_shrink_past_a_note() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::ArrowRight, Modifiers::ALT);
    let eight = Ticks::try_from(8.0).unwrap();
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.length(), eight);
    for _ in 0..2 {
        press(&mut ui, Key::ArrowLeft, Modifiers::ALT);
    }
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.length(), Ticks::BAR);
    assert_eq!(handle.status().undo_depth, base + 2);

    press(&mut ui, Key::ArrowRight, Modifiers::ALT);
    execute(&handle, "note add", &["t1", "C4", "4", "1"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.length(), eight);
    assert_eq!(handle.status().undo_depth, base);
    ui.get_by_label_contains("clip c1 cannot end at beat 4: note n1 starts at beat 4");
    ui.get_by_label("bar 1  c1");
}

#[test]
fn comma_and_period_change_repeats_within_the_supported_range() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let base = handle.status().undo_depth;
    for _ in 0..2 {
        press(&mut ui, Key::Period, Modifiers::NONE);
    }
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 3);
    assert_eq!(handle.status().undo_depth, base + 2);
    for _ in 0..3 {
        press(&mut ui, Key::Comma, Modifiers::NONE);
    }
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 1);
    assert_eq!(handle.status().undo_depth, base + 4);

    execute(&handle, "clip loop", &["c1", "999"]);
    let base = handle.status().undo_depth;
    press(&mut ui, Key::Period, Modifiers::NONE);
    let status = handle.status().undo_depth;
    press(&mut ui, Key::Period, Modifiers::NONE);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.loops(), 1000);
    assert_eq!(handle.status().undo_depth, base + 1);
    assert_eq!(handle.status().undo_depth, status);
    ui.get_by_label("bar 1  c1 ×1000");
}

#[test]
fn shift_l_sets_the_song_loop_to_the_clip_span_with_repeats() {
    let (handle, mut ui) = arrangement();
    execute(&handle, "clip add", &["t1", "8", "4"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    let base = handle.status().undo_depth;
    ui.key_press(Key::ArrowRight);
    ui.key_press(Key::ArrowRight);
    press(&mut ui, Key::L, Modifiers::SHIFT);
    let project = handle.snapshot();
    let region = project.loop_region();
    assert_eq!(region.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(region.end(), Ticks::try_from(16.0).unwrap());
    assert_eq!(handle.status().undo_depth, base + 1);
    ui.get_by_label("bar 3  c1 ×2");
}

#[test]
fn clip_edits_are_inert_without_a_clip_or_timeline_focus() {
    let (handle, mut ui) = arrangement();
    let base = handle.status().undo_depth;
    for (key, modifiers) in [
        (Key::ArrowLeft, Modifiers::SHIFT),
        (Key::ArrowRight, Modifiers::SHIFT),
        (Key::ArrowUp, Modifiers::SHIFT),
        (Key::ArrowDown, Modifiers::SHIFT),
        (Key::D, Modifiers::NONE),
        (Key::D, Modifiers::CTRL),
        (Key::ArrowLeft, Modifiers::ALT),
        (Key::ArrowRight, Modifiers::ALT),
        (Key::Comma, Modifiers::NONE),
        (Key::Period, Modifiers::NONE),
        (Key::L, Modifiers::SHIFT),
    ] {
        press(&mut ui, key, modifiers);
        ui.get_by_label("bar 1");
    }
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    assert_eq!(handle.status().undo_depth, base);

    press(&mut ui, Key::Enter, Modifiers::NONE);
    press(&mut ui, Key::Tab, Modifiers::NONE);
    for key in [Key::D, Key::Comma, Key::Period] {
        press(&mut ui, key, Modifiers::NONE);
    }
    assert_eq!(handle.status().undo_depth, base + 1);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 1);
    let project = handle.snapshot();
    let clip = project.clip("c1").unwrap().1;
    assert_eq!(clip.loops(), 1);
    assert!(!clip.muted());
}
