//! Mixer gestures against a real, device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "the mixer fixture does not use the roll helpers")]
mod roll;

use std::{cell::Cell, rc::Rc};

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Shape,
    vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_dsp::MeterFrame;
use ff_engine::SessionHandle;
use ff_ui::{App, UiOptions};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn mixer(handle: &SessionHandle) -> Window {
    let mut ui = frame(handle);
    ui.key_press(Key::X);
    ui.step();
    ui
}

fn control(ui: &Window, label: &str, strip: usize) -> Pos2 {
    let mut positions: Vec<_> = ui
        .query_all_by_label(label)
        .map(|node| node.rect().center())
        .collect();
    positions.sort_by(|a, b| a.x.total_cmp(&b.x));
    positions[strip]
}

fn point(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
}

fn button(ui: &mut Window, pos: Pos2, pressed: bool) {
    ui.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2, count: usize) {
    point(ui, pos);
    for _ in 0..count {
        button(ui, pos, true);
        button(ui, pos, false);
    }
    ui.step();
}

fn scroll(ui: &mut Window, pos: Pos2, notches: f32) {
    point(ui, pos);
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, notches),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: MouseWheelSource::Wheel,
    });
    ui.step();
}

#[test]
fn arrangement_selection_reveals_and_tints_a_strip_without_moving_master() {
    let handle = session();
    for _ in 0..11 {
        execute(&handle, "track add", &[]);
    }
    let mut ui = mixer(&handle);
    let master = control(&ui, "Output", 0);
    let first = control(&ui, "Volume fader t1", 0);
    point(&mut ui, first);
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(-23.0, 0.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: MouseWheelSource::Trackpad,
    });
    for _ in 0..12 {
        ui.step();
    }
    let moved = control(&ui, "Volume fader t1", 0);
    assert!(moved.x < first.x && moved.x > first.x - 40.0);
    assert_eq!(control(&ui, "Output", 0), master);

    // Tab returns to Arrangement, where Down selects the next track.
    ui.key_press(Key::Tab);
    ui.step();
    for _ in 0..11 {
        ui.key_press(Key::ArrowDown);
        ui.step();
    }
    for _ in 0..20 {
        ui.step();
    }
    assert_eq!(handle.status().armed.as_deref(), Some("t12"));
    let selected = control(&ui, "t12", 0);
    assert!(selected.x > first.x && selected.x < master.x);
    assert_eq!(control(&ui, "Output", 0), master);
    let palette = ff_ui::Palette::default();
    let tint = palette.mix(palette.track_colour("t12"), 0.16);
    assert!(ui.output().shapes.iter().any(|item| {
        matches!(&item.shape, Shape::Rect(rect)
            if rect.rect.contains(selected) && rect.fill == tint && rect.rect.height() > 90.0)
    }));
    assert!(!ui.output().shapes.iter().any(|item| {
        matches!(&item.shape, Shape::Rect(rect)
            if rect.rect.contains(selected) && rect.stroke.color == palette.accent())
    }));
}

#[test]
fn tall_fader_previews_a_drag_and_resets_on_double_click() {
    let handle = session();
    let mut ui = mixer(&handle);
    let base = handle.status().undo_depth;
    let fader = ui.get_by_label("Volume fader t1").rect();
    assert!(fader.height() >= 90.0);
    let start = fader.center();
    let end = fader.center_bottom() - vec2(0.0, 2.0);
    point(&mut ui, start);
    button(&mut ui, start, true);
    point(&mut ui, end);
    ui.get_by_label("-60.0 dB");
    assert_eq!(handle.snapshot().tracks()[0].volume_db().to_bits(), 0);
    assert_eq!(handle.status().undo_depth, base);
    button(&mut ui, end, false);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        (-60.0_f64).to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 1);

    let fader = ui.get_by_label("Volume fader t1").rect();
    click(&mut ui, fader.center_bottom() - vec2(0.0, 4.0), 2);
    assert_eq!(handle.snapshot().tracks()[0].volume_db().to_bits(), 0);
    assert_eq!(handle.status().undo_depth, base + 2);
    scroll(&mut ui, start, -1.0);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        (-1.0_f64).to_bits()
    );

    // Shift-drag the track from a point far from unity; it nudges instead of jumping there.
    let before = handle.status().undo_depth;
    ui.event(Event::ModifiersChanged(Modifiers::SHIFT));
    point(&mut ui, start);
    ui.event(Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::SHIFT,
    });
    ui.step();
    point(&mut ui, start + vec2(0.0, 20.0));
    assert_eq!(handle.status().undo_depth, before);
    ui.event(Event::PointerButton {
        pos: start + vec2(0.0, 20.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::SHIFT,
    });
    ui.step();
    assert!((-4.0..-1.0).contains(&handle.snapshot().tracks()[0].volume_db()));
    assert_eq!(handle.status().undo_depth, before + 1);

    ui.event(Event::ModifiersChanged(Modifiers::NONE));
    click(&mut ui, fader.center_top() + vec2(0.0, 1.0), 1);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        6.0_f64.to_bits()
    );
    assert_eq!(handle.status().undo_depth, before + 2);
}

fn mixer_with_reading(handle: &SessionHandle, read: impl Fn(&mut MeterFrame) + 'static) -> Window {
    let handle = handle.clone();
    let mut ui = Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    App::new(
                        ui.ctx(),
                        handle.clone(),
                        UiOptions {
                            parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                            controller: None,
                        },
                    )
                })
                .show_with_meter_reading(ui, &read);
            },
            None,
        );
    ui.key_press(Key::X);
    ui.step();
    ui
}

#[test]
fn peak_hold_follows_the_track_when_its_id_is_renumbered() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    let initial = Rc::new(Cell::new(true));
    let mut ui = mixer_with_reading(&handle, {
        let initial = Rc::clone(&initial);
        move |frame| {
            if initial.get() {
                frame.set_levels([("t1", [1.5, 0.0]), ("t2", [0.25, 0.0])], [0.0; 2], 0.0);
            } else {
                frame.set_levels([("t1", [0.0; 2])], [0.0; 2], 0.0);
            }
        }
    });
    assert!(ui.query_by_label("3.5 dBFS").is_some());
    initial.set(false);
    execute(&handle, "track remove", &["t1"]);
    ui.step();
    assert!(ui.query_by_label("3.5 dBFS").is_none());
    assert!(ui.query_by_label("-12.0 dBFS").is_some());
}

#[test]
fn peak_box_latches_clip_until_cleared_and_master_shows_gain_reduction() {
    let handle = session();
    let reading = Rc::new(Cell::new(1.5));
    let mut ui = mixer_with_reading(&handle, {
        let reading = Rc::clone(&reading);
        move |frame| frame.set_levels([("t1", [reading.get(), 0.0])], [0.5, 0.0], -6.0)
    });
    let hold = ui
        .query_by_label("Clear peak hold for t1")
        .expect("clickable peak box")
        .rect();
    let red = Color32::from_rgb(0xff, 0x5f, 0x57);
    let clipped = |ui: &Window| {
        ui.output().shapes.iter().any(|item| {
        matches!(&item.shape, Shape::Rect(rect) if hold.contains_rect(rect.rect) && rect.fill == red)
    })
    };
    assert!(clipped(&ui));
    assert!(ui.query_by_label("3.5 dBFS").is_some());
    reading.set(0.0);
    ui.step();
    assert!(clipped(&ui));
    assert!(ui.query_by_label("3.5 dBFS").is_some());

    // Clearing also discards a repeated copy of the sample already on screen.
    reading.set(1.5);
    click(&mut ui, hold.center(), 1);
    assert!(!clipped(&ui));
    assert!(ui.query_by_label("-inf").is_some());
    assert!(ui.query_by_label("-6.0 dBFS").is_some());
    reading.set(1.25);
    ui.step();
    assert!(clipped(&ui));
    assert!(ui.query_by_label("1.9 dBFS").is_some());

    assert!(ui.query_by_label("-6.0 dB").is_some());
    let master = ui.get_by_label("Volume fader master").rect();
    let gr = ui
        .output()
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            Shape::Rect(rect)
                if rect.fill == ff_ui::Palette::default().accent()
                    && rect.rect.width() <= 7.0
                    && rect.rect.right() < master.left()
                    && rect.rect.left() > master.left() - 70.0
                    && master.y_range().contains(rect.rect.top())
                    && rect.rect.height() > 10.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("amber gain reduction bar inside the Master meter");
    assert!((gr.top() - master.top() - 4.0).abs() < 1.0);
    assert!((gr.height() - (master.height() - 8.0) * 0.25).abs() < 1.0);
    execute(&handle, "master limiter", &["off"]);
    ui.step();
    assert!(ui.query_by_label("-6.0 dB").is_none());
}

#[test]
fn previews_a_fader_and_pan_locally_then_commits_on_release() {
    let handle = session();
    let mut ui = mixer(&handle);
    let base = handle.status().undo_depth;
    let start = control(&ui, "0.0 dB", 0);
    let end = start + vec2(0.0, 40.0);
    point(&mut ui, start);
    button(&mut ui, start, true);
    point(&mut ui, end);
    ui.get_by_label("-10.0 dB");
    assert_eq!(handle.snapshot().tracks()[0].volume_db().to_bits(), 0);
    assert_eq!(handle.status().undo_depth, base);
    button(&mut ui, end, false);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        (-10.0_f64).to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 1);

    let start = control(&ui, "C", 0);
    let end = start + vec2(30.0, 0.0);
    point(&mut ui, start);
    button(&mut ui, start, true);
    point(&mut ui, end);
    ui.get_by_label("30R");
    assert_eq!(handle.snapshot().tracks()[0].pan().to_bits(), 0);
    button(&mut ui, end, false);
    assert!((handle.snapshot().tracks()[0].pan() - 0.3).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base + 2);

    let end = start + vec2(-80.0, 0.0);
    point(&mut ui, start);
    button(&mut ui, start, true);
    point(&mut ui, end);
    ui.get_by_label("50L");
    ui.key_press(Key::Escape);
    ui.step();
    ui.get_by_label("30R");
    button(&mut ui, end, false);
    assert!((handle.snapshot().tracks()[0].pan() - 0.3).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, base + 2);
}

#[test]
fn clicks_choose_and_arm_strips_and_toggle_their_flags() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "return add", &["Verb", "--effect", "reverb"]);
    let mut ui = mixer(&handle);
    ui.key_press(Key::Tab);
    ui.step();
    let base = handle.status().undo_depth;
    let bass = control(&ui, "Bass", 0);
    click(&mut ui, bass, 1);
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, base);
    ui.key_press(Key::Minus);
    ui.step();
    assert_eq!(
        handle.snapshot().tracks()[1].volume_db().to_bits(),
        (-1.0_f64).to_bits()
    );

    let solo = control(&ui, "S", 1);
    click(&mut ui, solo, 1);
    assert!(handle.snapshot().tracks()[1].soloed());
    let mute = control(&ui, "M", 2);
    click(&mut ui, mute, 1);
    assert!(handle.snapshot().returns()[0].muted());
    let limiter = control(&ui, "LIM", 0);
    click(&mut ui, limiter, 1);
    assert!(!handle.snapshot().master().limiter);
    assert_eq!(handle.status().undo_depth, base + 4);
}

#[test]
fn clicking_any_mixer_strip_opens_its_inspector() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track insert add", &["t2", "eq"]);
    execute(&handle, "clip add", &["t2", "0", "4"]);
    execute(&handle, "return add", &["Room", "--effect", "reverb"]);
    let mut ui = mixer(&handle);
    assert!(ui.query_by_label("Return effects").is_none());

    let room = control(&ui, "Room", 0);
    click(&mut ui, room, 1);
    ui.get_by_label("Return effects");
    ui.get_by_label("Collapse Reverb");

    let bass = control(&ui, "Bass", 0);
    click(&mut ui, bass, 1);
    ui.get_by_label("Collapse EQ");
    assert!(ui.query_by_label("Return effects").is_none());

    let master = control(&ui, "Output", 0);
    click(&mut ui, master, 1);
    ui.get_by_label("Master effects");
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));

    let room = control(&ui, "Room", 0);
    click(&mut ui, room, 1);
    let track_header = ui.get_by_label_contains("t2 Bass").rect();
    click(&mut ui, track_header.right_center() + vec2(10.0, 0.0), 1);
    ui.get_by_label("Collapse EQ");
    assert!(ui.query_by_label("Return effects").is_none());

    let room = control(&ui, "Room", 0);
    click(&mut ui, room, 1);
    for key in [Key::Tab, Key::Enter] {
        ui.key_press(key);
        ui.step();
    }
    ui.get_by_label("Mixer");
    assert!(ui.query_by_label("Return effects").is_none());
    ui.get_by_label("MIDI clip c1");
    // Enter now acts on the piano roll rather than the arrangement.
    ui.key_press(Key::Enter);
    ui.step();
    assert_eq!(handle.snapshot().clip("c1").unwrap().1.notes().len(), 1);
    // Shift+Tab switches the unified Detail drawer to Device View for t2.
    ui.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    ui.step();
    ui.get_by_label("Collapse EQ");
}

#[test]
fn return_and_master_rows_stay_pinned_and_open_the_inspector_without_the_mixer() {
    let handle = session();
    for _ in 0..24 {
        execute(&handle, "track add", &[]);
    }
    execute(&handle, "return add", &["Room", "--effect", "reverb"]);
    execute(&handle, "master volume", &["-3"]);
    execute(&handle, "master limiter", &["off"]);
    execute(&handle, "master effect add", &["eq"]);
    let mut ui = frame(&handle);
    let track = ui.get_by_label_contains("t1 ").rect();
    let room = ui.get_by_label_contains("r1 Room").rect();
    let master = ui
        .get_by_label_contains("Master  -3.0 dB  Limiter off")
        .rect();
    assert!(track.bottom() <= room.top() && room.bottom() <= master.top());

    scroll(&mut ui, track.center(), -16.0);
    assert!(ui.query_by_label_contains("t1 ").is_none());
    assert_eq!(ui.get_by_label_contains("r1 Room").rect(), room);
    assert_eq!(
        ui.get_by_label_contains("Master  -3.0 dB  Limiter off")
            .rect(),
        master
    );

    click(&mut ui, room.center(), 1);
    ui.get_by_label("Return effects");
    ui.get_by_label("Collapse Reverb");
    let master = ui
        .get_by_label_contains("Master  -3.0 dB  Limiter off")
        .rect();
    click(&mut ui, master.center(), 1);
    ui.get_by_label("Master effects");
    ui.get_by_label("Collapse EQ");
    assert!(ui.query_by_label("Mixer").is_none());
}

#[test]
fn only_consecutive_primary_clicks_on_a_control_can_reset_it() {
    let handle = session();
    execute(&handle, "track volume", &["t1", "-10"]);
    let mut ui = mixer(&handle);
    let base = handle.status().undo_depth;
    let fader = control(&ui, "-10.0 dB", 0);
    let track = ui.get_by_label_contains("t1 ").rect().center();
    let primary = PointerButton::Primary;
    for sequence in [
        [
            (1.0, fader, primary),
            (1.35, fader, PointerButton::Secondary),
            (1.5, fader, primary),
        ],
        [
            (2.0, fader, primary),
            (2.1, track, primary),
            (2.2, fader, primary),
        ],
    ] {
        for (time, pos, button) in sequence {
            ui.input_mut().time = Some(time);
            point(&mut ui, pos);
            for (offset, pressed) in [(0.0, true), (0.01, false)] {
                ui.input_mut().time = Some(time + offset);
                ui.event(Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
                ui.step();
            }
        }
        assert_eq!(handle.status().undo_depth, base);
        assert_eq!(
            handle.snapshot().tracks()[0].volume_db().to_bits(),
            (-10.0_f64).to_bits()
        );
    }
}

#[test]
fn resets_controls_and_wheel_steps_once_per_notch() {
    let handle = session();
    execute(&handle, "return add", &["Verb", "--effect", "reverb"]);
    execute(&handle, "send set", &["t1", "r1", "-5"]);
    execute(&handle, "track volume", &["t1", "-9.5"]);
    execute(&handle, "track pan", &["t1", "0.95"]);
    let mut ui = mixer(&handle);
    let base = handle.status().undo_depth;
    let start = control(&ui, "r1 -5.0", 0);
    let end = start + vec2(0.0, -80.0);
    point(&mut ui, start);
    button(&mut ui, start, true);
    point(&mut ui, end);
    ui.get_by_label("r1 6.0");
    button(&mut ui, end, false);
    assert_eq!(
        handle.snapshot().tracks()[0].sends()[0]
            .level_db()
            .to_bits(),
        6.0_f64.to_bits()
    );

    let send = control(&ui, "r1 6.0", 0);
    click(&mut ui, send, 2);
    assert_eq!(handle.snapshot().tracks()[0].sends(), []);
    let fader = control(&ui, "-9.5 dB", 0);
    click(&mut ui, fader, 2);
    assert_eq!(handle.snapshot().tracks()[0].volume_db().to_bits(), 0);
    let pan = control(&ui, "95R", 0);
    click(&mut ui, pan, 2);
    assert_eq!(handle.snapshot().tracks()[0].pan().to_bits(), 0);

    let fader = control(&ui, "0.0 dB", 0);
    scroll(&mut ui, fader, 1.0);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        1.0_f64.to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 5);
}

#[test]
fn counts_each_wheel_notch_at_the_end_stop() {
    let handle = session();
    execute(&handle, "track volume", &["t1", "5.5"]);
    let mut ui = mixer(&handle);
    let base = handle.status().undo_depth;
    let fader = control(&ui, "5.5 dB", 0);
    scroll(&mut ui, fader, 2.0);
    assert_eq!(
        handle.snapshot().tracks()[0].volume_db().to_bits(),
        6.0_f64.to_bits()
    );
    assert_eq!(handle.status().undo_depth, base + 2);
}
