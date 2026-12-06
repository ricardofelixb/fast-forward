//! Outside edits and recording in a live session at explicit frame times.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "the motion tests only use the arrangement fixture"
)]
mod roll;

use std::time::Duration;

use egui::{
    Color32, Key, Modifiers, Shape, StrokeKind, ViewportId,
    epaint::{RectShape, TextShape},
};
use egui_kittest::Harness;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;
const CYAN: Color32 = Color32::from_rgb(0x5f, 0xd7, 0xd7);
const RED: Color32 = Color32::from_rgb(0xff, 0x5f, 0x57);

fn enabled(ui: &mut Window, value: bool) {
    ui.state_mut()
        .as_mut()
        .expect("window exists")
        .set_motion_enabled(value);
}

fn at(ui: &mut Window, time: f64) {
    ui.input_mut().time = Some(time);
    ui.step();
}

fn cue(ui: &Window, color: Color32) -> Option<(usize, &RectShape)> {
    ui.output()
        .shapes
        .iter()
        .enumerate()
        .find_map(|(index, clipped)| match &clipped.shape {
            Shape::Rect(rect)
                if rect.stroke_kind == StrokeKind::Inside
                    && rect.stroke.width.to_bits() == 2.0_f32.to_bits()
                    && rect.stroke.color == color
                    && rect.fill == Color32::TRANSPARENT =>
            {
                Some((index, rect))
            }
            _ => None,
        })
}

fn repaint(ui: &Window) -> Duration {
    ui.output().viewport_output[&ViewportId::ROOT].repaint_delay
}

fn rec(ui: &Window) -> Option<&TextShape> {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == "REC" => Some(text),
            _ => None,
        })
}

#[test]
fn rec_pulses_in_place_only_while_recording_with_motion_enabled() {
    let handle = session();
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let ink = |ui: &Window| {
        rec(ui).expect("recording label").galley.job.sections[0]
            .format
            .color
    };
    execute(&handle, "record", &[]);
    at(&mut ui, 0.5);
    assert_eq!(ink(&ui), RED);
    at(&mut ui, 1.125);
    assert_eq!(ink(&ui), RED, "motion is off in a bare App");
    execute(&handle, "stop", &[]);
    at(&mut ui, 1.25);

    enabled(&mut ui, true);
    execute(&handle, "record", &[]);
    at(&mut ui, 2.0);
    let slot = rec(&ui).unwrap().pos;
    for (time, share) in [
        (2.0, 1.0),
        (2.25, 1.0),
        (2.4, 0.8125),
        (2.5, 0.75),
        (2.75, 0.75),
        (2.9, 0.9375),
        (3.0, 1.0),
        (3.5, 0.75),
    ] {
        at(&mut ui, time);
        assert_eq!(ink(&ui), palette.mix(RED, share), "at {time}");
        assert_eq!(rec(&ui).unwrap().pos, slot);
    }
    enabled(&mut ui, false);
    at(&mut ui, 3.625);
    assert_eq!(ink(&ui), RED);
    enabled(&mut ui, true);
    at(&mut ui, 3.75);
    assert_eq!(ink(&ui), RED, "enabling motion starts at full red");

    execute(&handle, "stop", &[]);
    at(&mut ui, 4.0);
    at(&mut ui, 4.125);
    at(&mut ui, 4.25);
    assert!(rec(&ui).is_none());
    assert_eq!(repaint(&ui), Duration::MAX);
}

#[test]
fn outside_edits_outline_the_whole_clip_below_selection_then_fade() {
    let handle = session();
    let mut ui = frame(&handle);
    enabled(&mut ui, true);
    ui.key_press(Key::Tab);
    at(&mut ui, 0.5);

    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    at(&mut ui, 4.0);
    let (index, outline) = cue(&ui, CYAN).expect("new outside clip");
    let foreground = Palette::default().visuals().text_color();
    assert!(ui.output().shapes[index + 1..].iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.rect == outline.rect
            && rect.stroke_kind == StrokeKind::Outside && rect.stroke.color == foreground
            && rect.stroke.width.to_bits() == 2.0_f32.to_bits())
    }));
    let span = outline.rect;
    let strip = Palette::default().track_colour("t1");
    assert!(ui.output().shapes[..index].iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect) if rect.fill == strip
            && rect.rect.left().to_bits() == span.left().to_bits()
            && ((rect.rect.right() + rect.rect.width()) - span.right()).abs() < 0.01)
    }));
    at(&mut ui, 4.375);
    assert!(cue(&ui, CYAN).is_some());
    assert!(repaint(&ui) <= Duration::from_millis(26));
    at(&mut ui, 4.5);
    assert!(cue(&ui, CYAN.gamma_multiply(0.25)).is_some());
    assert!(repaint(&ui) < Duration::MAX);
    at(&mut ui, 4.6);
    assert!(cue(&ui, CYAN).is_none());
    assert!(cue(&ui, CYAN.gamma_multiply(0.25)).is_none());
    assert_eq!(repaint(&ui), Duration::MAX);

    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    at(&mut ui, 5.0);
    assert!(cue(&ui, CYAN).is_some(), "clip contents changed");
    execute(&handle, "clip remove", &["c1"]);
    at(&mut ui, 5.125);
    at(&mut ui, 5.25);
    assert!(cue(&ui, CYAN).is_none());
    assert_eq!(repaint(&ui), Duration::MAX);
}

#[test]
fn window_edits_suppress_their_own_cue_but_keep_a_pending_outside_edit() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    enabled(&mut ui, true);
    ui.key_press(Key::Tab);
    at(&mut ui, 0.5);
    assert!(cue(&ui, CYAN).is_none(), "initial load");

    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    at(&mut ui, 1.0);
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
    assert!(cue(&ui, CYAN).is_none(), "window resize");

    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    ui.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    at(&mut ui, 2.0);
    assert!(
        cue(&ui, CYAN).is_some(),
        "the edit before the window resize is still visible"
    );
}

#[test]
fn replacements_and_toggling_motion_do_not_replay_edits() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("other.ffp");
    let file = file.to_str().unwrap();
    let other = session();
    execute(&other, "clip add", &["t1", "0", "8"]);
    execute(&other, "save", &[file]);
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    let mut ui = frame(&handle);
    enabled(&mut ui, true);
    at(&mut ui, 0.5);
    let first = temp.path().join("first.ffp");
    execute(&handle, "save", &[first.to_str().unwrap()]);
    at(&mut ui, 0.75);
    assert!(cue(&ui, CYAN).is_none(), "save only changed the path");

    execute(&handle, "note add", &["t1", "A4", "0", "1"]);
    at(&mut ui, 1.0);
    assert!(cue(&ui, CYAN).is_some());
    execute(&handle, "open", &["--discard"]);
    at(&mut ui, 1.125);
    assert_eq!(handle.status().revision, 0);
    assert!(cue(&ui, CYAN).is_none(), "same-path replacement reuses c1");

    execute(&handle, "open", &[file]);
    execute(&handle, "note add", &["t1", "E4", "0", "1"]);
    at(&mut ui, 1.5);
    assert_eq!(handle.status().revision, 1);
    assert!(cue(&ui, CYAN).is_none(), "path changed despite a revision");
    execute(&handle, "note add", &["t1", "A4", "0", "1"]);
    at(&mut ui, 2.0);
    assert!(cue(&ui, CYAN).is_some());
    enabled(&mut ui, false);
    at(&mut ui, 2.125);
    assert!(cue(&ui, CYAN).is_none());
    // Drain egui's extra repaint from the published edit, still inside the hold.
    at(&mut ui, 2.1875);
    assert_eq!(repaint(&ui), Duration::MAX);
    execute(&handle, "note add", &["t1", "C4", "1", "1"]);
    at(&mut ui, 2.25);
    assert!(cue(&ui, CYAN).is_none());
    enabled(&mut ui, true);
    at(&mut ui, 2.375);
    assert!(cue(&ui, CYAN).is_none());
    assert_eq!(repaint(&ui), Duration::MAX);

    execute(&handle, "clip add", &["t1", "400", "4"]);
    at(&mut ui, 3.0);
    at(&mut ui, 3.125);
    assert!(cue(&ui, CYAN).is_none(), "offscreen clip");
    assert_eq!(repaint(&ui), Duration::MAX);
}
