//! The roll follows the timeline cursor in a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::{Key, Modifiers, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_engine::SessionHandle;
use ff_ui::App;
use roll::{execute, focus_roll, frame, notes_painted, session};

type Window = Harness<'static, Option<App>>;

fn song() -> SessionHandle {
    let handle = session();
    for (start, notes) in [("0", ["0", "1"].as_slice()), ("8", &["8", "9", "10"])] {
        execute(&handle, "clip add", &["t1", start, "4"]);
        for beat in notes {
            execute(
                &handle,
                "note add",
                &["t1", "C4", beat, "0.5", "--vel", "127"],
            );
        }
    }
    handle
}

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

#[test]
fn roll_paints_only_the_clip_at_the_timeline_cursor() {
    let mut ui = frame(&song());
    focus_roll(&mut ui);
    focus_timeline(&mut ui);
    let first = notes_painted(&ui).next().unwrap();
    assert_eq!(notes_painted(&ui).count(), 2);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(notes_painted(&ui).count(), 0);
    press(&mut ui, Key::ArrowRight);
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));
}

fn focus_timeline(ui: &mut Window) {
    press(ui, Key::Tab);
    press(ui, Key::Tab);
}

fn move_bars(ui: &mut Window, offset: usize) {
    for _ in 0..offset {
        ui.key_press(Key::ArrowRight);
    }
    ui.step();
}

fn open_bar(ui: &mut Window, offset: usize) {
    press(ui, Key::Tab);
    move_bars(ui, offset);
    press(ui, Key::Enter);
}

#[test]
fn enter_adds_at_the_chosen_clip_start() {
    let handle = song();
    let mut ui = frame(&handle);
    open_bar(&mut ui, 2);
    press(&mut ui, Key::ArrowUp); // C4 already starts at beat eight.
    press(&mut ui, Key::Enter);
    let project = handle.snapshot();
    let clips = project.tracks()[0].clips();
    assert_eq!(clips[0].notes().len(), 2);
    assert_eq!(clips[1].notes().len(), 4);
    assert_eq!(clips[1].notes()[1].start(), Ticks::try_from(8.0).unwrap());
}

#[test]
fn cursor_stops_before_the_neighbor_or_the_end_of_a_loop_window() {
    for (loops, end) in [("1", 8.0), ("2", 4.0)] {
        let handle = song();
        execute(&handle, "clip loop", &["c1", loops]);
        let mut ui = frame(&handle);
        focus_roll(&mut ui);
        for _ in 0..100 {
            ui.key_press(Key::ArrowRight);
        }
        press(&mut ui, Key::Enter);
        let project = handle.snapshot();
        let clips = project.tracks()[0].clips();
        assert_eq!(clips[0].notes().len(), 3);
        assert_eq!(clips[1].notes().len(), 3);
        let start = clips[0].notes()[2].start().beats();
        assert!((end - 0.25..end).contains(&start), "start: {start}");
        assert_eq!(clips[0].length(), Ticks::try_from(end).unwrap());

        for _ in 0..100 {
            ui.key_press(Key::ArrowLeft);
        }
        press(&mut ui, Key::P);
        assert!(handle.status().transport.position.abs() < f64::EPSILON);
    }
}

#[test]
fn enter_stays_in_the_visible_part_of_a_trimmed_clip() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "0", "0.5"]);
    execute(&handle, "clip span", &["c1", "2"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    for _ in 0..100 {
        ui.key_press(Key::ArrowRight);
    }
    press(&mut ui, Key::Enter);

    let project = handle.snapshot();
    let [clip] = project.tracks()[0].clips() else {
        panic!("the piano roll put the note in another clip");
    };
    assert_eq!(clip.notes().len(), 2);
    assert!((1.75..2.0).contains(&clip.notes()[1].start().beats()));
    assert_eq!(notes_painted(&ui).count(), 2);
}

#[test]
fn a_new_neighbor_cannot_capture_enter_from_an_unsnapped_cursor() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "5"]);
    execute(&handle, "note add", &["t1", "C4", "0", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let note = notes_painted(&ui).next().unwrap();
    let point = note.left_center() + vec2(note.width() * 7.99975, 0.0);
    ui.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    ui.hover_at(point);
    ui.drag_at(point);
    ui.step();
    ui.drop_at(point);
    ui.step();
    ui.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    press(&mut ui, Key::P);
    assert!((handle.status().transport.position - 8.0).abs() < f64::EPSILON);

    execute(&handle.clone(), "clip add", &["t1", "8", "4"]);
    ui.step();
    press(&mut ui, Key::Enter);
    let project = handle.snapshot();
    let clips = project.tracks()[0].clips();
    assert_eq!(clips[1].notes(), []);
    assert_eq!(clips[0].notes().len(), 2);
    assert!(clips[0].notes()[1].start() < clips[1].start());
}

#[test]
fn select_all_deletes_only_the_chosen_clip_notes_in_one_step() {
    let handle = song();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let depth = handle.status().undo_depth;
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    press(&mut ui, Key::Delete);
    let project = handle.snapshot();
    let clips = project.tracks()[0].clips();
    assert_eq!(clips[0].notes(), []);
    assert_eq!(clips[1].notes().len(), 3);
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn moving_before_the_clip_start_sends_no_edit_but_the_session_checks_the_end() {
    let handle = song();
    let mut ui = frame(&handle);
    open_bar(&mut ui, 2);
    press(&mut ui, Key::Enter);
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    ui.step();
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, depth);
    assert!(ui.query_by_label_contains("cannot start at beat").is_none());

    let note = notes_painted(&ui).next().unwrap();
    let from = note.center();
    let to = from - vec2(note.width(), 0.0);
    ui.hover_at(from);
    ui.drag_at(from);
    ui.step();
    ui.hover_at(to);
    ui.step();
    assert_eq!(notes_painted(&ui).next(), Some(note));
    ui.drop_at(to);
    ui.step();
    assert_eq!(handle.snapshot(), before);
    assert_eq!(handle.status().undo_depth, depth);
    assert!(ui.query_by_label_contains("cannot start at beat").is_none());

    execute(&handle, "clip add", &["t1", "12", "4"]);
    execute(&handle, "note add", &["t1", "C4", "11.75", "0.25"]);
    ui.key_press_modifiers(Modifiers::CTRL, Key::A);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    ui.step();
    ui.get_by_label_contains("cannot start at beat 12");
}

#[test]
fn entering_on_an_empty_bar_extends_the_clip_and_keeps_the_note_selected() {
    let handle = song();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    focus_timeline(&mut ui);
    move_bars(&mut ui, 1);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::Enter);
    let project = handle.snapshot();
    let clip = &project.tracks()[0].clips()[0];
    assert_eq!(clip.notes().len(), 3);
    assert_eq!(clip.end(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.notes()[2].start(), Ticks::BAR);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    for _ in 0..3 {
        ui.key_press(Key::Period);
    }
    ui.step();
    assert_eq!(
        handle.snapshot().tracks()[0].clips()[0].notes()[2]
            .pitch()
            .midi(),
        61
    );
    assert_eq!(notes_painted(&ui).count(), 3);
}

#[test]
fn entering_after_clip_removal_creates_a_new_clip_and_selects_the_note() {
    let handle = song();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    execute(&handle.clone(), "clip remove", &["c1"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 0);
    press(&mut ui, Key::Enter);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    ui.step();
    let project = handle.snapshot();
    let clip = &project.tracks()[0].clips()[0];
    assert_eq!(clip.id(), "c3");
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(clip.end(), Ticks::BAR);
    assert_eq!(clip.notes().len(), 1);
    assert_eq!(clip.notes()[0].pitch().midi(), 61);
}

#[test]
fn roll_updates_after_another_client_removes_or_moves_a_clip() {
    let handle = song();
    let other = handle.clone();
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    focus_timeline(&mut ui);
    let first = notes_painted(&ui).next().unwrap();
    execute(&other, "clip remove", &["c1"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 0);

    for _ in 0..4 {
        ui.key_press(Key::ArrowRight);
    }
    ui.step();
    execute(&other, "clip move", &["c2", "16"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));

    // Bar five remains inside c2 after its start moves one beat earlier.
    execute(&other, "clip move", &["c2", "15"]);
    ui.step();
    assert_eq!(notes_painted(&ui).count(), 3);
    assert_eq!(notes_painted(&ui).next(), Some(first));
}
