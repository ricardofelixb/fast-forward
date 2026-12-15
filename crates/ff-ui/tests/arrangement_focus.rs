//! Unified Arrangement focus, selection-aware Delete, and cross-pane shortcuts.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "these tests drive the arrangement, roll, mixer, and patch"
)]
mod roll;

use egui::{Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Ticks;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn press(ui: &mut Window, key: Key) {
    ui.key_press(key);
    ui.step();
}

fn press_mod(ui: &mut Window, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn outlines(ui: &Window, colour: Color32) -> Vec<Rect> {
    ui.output()
        .shapes
        .iter()
        .filter_map(|clipped| {
            let Shape::Rect(rect) = &clipped.shape else {
                return None;
            };
            (rect.fill == Color32::TRANSPARENT && rect.stroke.color == colour).then_some(rect.rect)
        })
        .collect()
}

fn bar_cursor(ui: &Window) -> Rect {
    outlines(ui, Palette::default().visuals().text_color())
        .into_iter()
        .next()
        .expect("timeline bar cursor")
}

fn lane_y(ui: &Window, track: &str) -> f32 {
    ui.get_by_label_contains(&format!("{track} "))
        .rect()
        .center()
        .y
}

fn click_with(ui: &mut Window, pos: Pos2, modifiers: Modifiers) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        });
        ui.step();
    }
    ui.step();
}

fn drag_body(ui: &mut Window, from: Pos2, to: Pos2) {
    ui.event(Event::PointerMoved(from));
    ui.step();
    ui.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    ui.event(Event::PointerMoved(to));
    ui.step();
    ui.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

#[test]
fn arrangement_focus_handles_track_and_clip_shortcuts_without_tab() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "8"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1", "--vel", "127"]);
    execute(&handle, "seek", &["4"]);
    let mut ui = frame(&handle);

    // One unified focus outline spans both track headers and the timeline lanes.
    let header = ui.get_by_label_contains("t1 ").rect();
    let cursor = bar_cursor(&ui);
    let accent = Palette::default().accent();
    let focus_rects = outlines(&ui, accent);
    assert!(
        focus_rects
            .iter()
            .any(|rect| rect.left() <= header.left() && rect.right() >= cursor.right()),
        "expected one unified Arrangement outline spanning track list and timeline, got {focus_rects:?}"
    );

    // Track controls work immediately in default Arrangement focus (no Tab).
    press(&mut ui, Key::M);
    assert!(handle.snapshot().tracks()[0].muted());
    press(&mut ui, Key::M);
    assert!(!handle.snapshot().tracks()[0].muted());

    press(&mut ui, Key::S);
    assert!(handle.snapshot().tracks()[0].soloed());
    press(&mut ui, Key::S);
    assert!(!handle.snapshot().tracks()[0].soloed());

    press(&mut ui, Key::Equals);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        1.0_f64.to_bits()
    );
    press(&mut ui, Key::Minus);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        0.0_f64.to_bits()
    );

    press(&mut ui, Key::CloseBracket);
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        0.1_f64.to_bits()
    );
    press(&mut ui, Key::OpenBracket);
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        0.0_f64.to_bits()
    );

    press(&mut ui, Key::J);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::K);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));

    press(&mut ui, Key::B);
    ui.get_by_label_contains("Instrument  t1");
    press(&mut ui, Key::Escape);

    // Clip controls work immediately in the same Arrangement focus (no Tab).
    press(&mut ui, Key::D);
    assert!(!handle.snapshot().clip("c1").unwrap().1.muted());
    press(&mut ui, Key::Num0);
    assert!(handle.snapshot().clip("c1").unwrap().1.muted());
    press(&mut ui, Key::Num0);
    assert!(!handle.snapshot().clip("c1").unwrap().1.muted());

    press_mod(&mut ui, Modifiers::CTRL, Key::C);
    execute(&handle, "seek", &["12"]);
    ui.step();
    press_mod(&mut ui, Modifiers::CTRL, Key::V);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 2);
    press_mod(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 1);

    // Enter opens Piano Roll directly without pressing Tab first; Escape returns to Arrangement.
    press(&mut ui, Key::Enter);
    press_mod(&mut ui, Modifiers::CTRL, Key::A);
    assert_eq!(roll::notes_painted(&ui).count(), 1);
    press(&mut ui, Key::Escape);
    press(&mut ui, Key::Num0);
    assert!(handle.snapshot().clip("c1").unwrap().1.muted());
    press(&mut ui, Key::Num0);

    execute(&handle, "seek", &["4"]);
    ui.step();
    press_mod(&mut ui, Modifiers::CTRL, Key::E);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 2);
    press_mod(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 1);

    press_mod(&mut ui, Modifiers::CTRL, Key::D);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 2);
    press_mod(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks()[0].clips().len(), 1);
}

#[test]
fn arrangement_delete_precedence_slice_clips_track_and_header_click() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "12"]);
    execute(&handle, "clip add", &["t2", "0", "4"]);
    execute(&handle, "clip add", &["t2", "8", "4"]);
    let mut ui = frame(&handle);

    // 1. Time-range slice deletion takes precedence over whole-clip / track deletion.
    let bar = bar_cursor(&ui);
    let y1 = lane_y(&ui, "t1");
    let from = pos2(bar.left() + bar.width() + 2.0, y1);
    let to = pos2(bar.left() + 2.0 * bar.width() + 2.0, y1);
    drag_body(&mut ui, from, to);
    press(&mut ui, Key::Delete);
    {
        let project = handle.snapshot();
        assert_eq!(project.tracks().len(), 2);
        let clips = project.track("t1").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
    }
    press_mod(&mut ui, Modifiers::CTRL, Key::Z);

    // 2. Multi-clip selection deletes all selected clips at once without deleting the track.
    let y2 = lane_y(&ui, "t2");
    let c2_pos = pos2(bar.center().x, y2);
    let c3_pos = pos2(bar.center().x + 2.0 * bar.width(), y2);
    click_with(&mut ui, c2_pos, Modifiers::NONE);
    ui.event(Event::ModifiersChanged(Modifiers::SHIFT));
    click_with(&mut ui, c3_pos, Modifiers::SHIFT);
    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().tracks().len(), 2);
    assert_eq!(handle.snapshot().track("t2").unwrap().clips(), []);

    // 3. No clip selected at cursor bar falls back to deleting the selected track.
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().tracks().len(), 1);
    assert_eq!(handle.snapshot().tracks()[0].id(), "t1");

    // 4. Automation mode deletes only the selected breakpoint, never the clip or track.
    execute(&handle, "automation set", &["t1", "volume", "0", "-6"]);
    ui.step();
    press(&mut ui, Key::E);
    press(&mut ui, Key::Comma);
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().tracks().len(), 1);
    assert_eq!(handle.snapshot().track("t1").unwrap().clips().len(), 1);
    let project = handle.snapshot();
    assert_eq!(project.track("t1").unwrap().automation(), []);
    press(&mut ui, Key::Escape);

    // 5. Clicking a track header clears clip selection so Delete removes the track even with a clip at bar 1.
    execute(&handle, "track add", &[]);
    ui.step();
    let header = ui.get_by_label_contains("t1 ").rect().center();
    click_with(&mut ui, header, Modifiers::NONE);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().tracks().len(), 1);
    assert_eq!(handle.snapshot().tracks()[0].name(), "t2");
}

#[test]
fn cross_pane_shortcuts_and_pane_precedence_stay_intact() {
    let handle = session();
    execute(&handle, "track add", &[]);
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "return add", &[]);
    let mut ui = frame(&handle);

    // Roll precedence: track shortcuts work, while [ / ] adjust grid and Delete removes notes.
    press(&mut ui, Key::Enter);
    press(&mut ui, Key::Enter); // add note in roll
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 1);
    press(&mut ui, Key::M);
    assert!(handle.snapshot().tracks()[0].muted());
    press(&mut ui, Key::M);
    press(&mut ui, Key::Equals);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        1.0_f64.to_bits()
    );
    press(&mut ui, Key::Minus);
    press(&mut ui, Key::CloseBracket);
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        0.0_f64.to_bits()
    );
    press(&mut ui, Key::Delete);
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 0);
    assert_eq!(handle.snapshot().tracks().len(), 2);
    press(&mut ui, Key::Escape);

    // Mixer precedence: strip keys target selected strip, while cross-pane keys (J/K, [/], B, C) work.
    press(&mut ui, Key::X);
    press(&mut ui, Key::CloseBracket);
    assert_eq!(
        handle.snapshot().tracks()[0].pan().to_bits(),
        0.1_f64.to_bits()
    );
    press(&mut ui, Key::OpenBracket);
    press(&mut ui, Key::J);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    press(&mut ui, Key::K);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Key::C);
    assert!(handle.status().click);
    press(&mut ui, Key::C);
    // ArrowRight moves to t2, then r1; M in Mixer mutes r1 (strip precedence).
    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::ArrowRight);
    press(&mut ui, Key::M);
    assert!(handle.snapshot().returns()[0].muted());
    assert!(!handle.snapshot().tracks()[0].muted());
    press(&mut ui, Key::M);
    // Back to t2 so the inspector shows a track, not the return.
    press(&mut ui, Key::ArrowLeft);
    press(&mut ui, Key::X);

    // Patch precedence: Tab from Arrangement reaches Patch in one step; track controls work while arrows edit patch.
    press(&mut ui, Key::I);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::S);
    assert!(handle.snapshot().track("t2").unwrap().soloed());
    press(&mut ui, Key::S);
    press(&mut ui, Key::I);

    // Keyboard MIDI precedence: piano keys do not trigger track/clip/transport shortcuts while enabled.
    press_mod(&mut ui, Modifiers::SHIFT, Key::M);
    let tracks_before = handle.snapshot().tracks().len();
    for key in [Key::A, Key::S, Key::D, Key::J, Key::K, Key::L, Key::M] {
        press(&mut ui, key);
    }
    assert_eq!(handle.snapshot().tracks().len(), tracks_before);
    assert!(!handle.snapshot().tracks()[0].muted());
    assert!(!handle.snapshot().tracks()[0].soloed());
    assert!(!handle.snapshot().clip("c1").unwrap().1.muted());
    assert!(!handle.snapshot().loop_region().enabled());
    press_mod(&mut ui, Modifiers::SHIFT, Key::M);
}
