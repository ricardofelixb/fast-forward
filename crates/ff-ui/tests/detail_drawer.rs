//! Unified bottom Detail View drawer, Shift+Tab switching, value pills, and Audio Clip View.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "uses session and execute helpers")]
mod roll;

use std::{fs, path::PathBuf};

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect,
    Role, Shape, TouchPhase, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Command, FadeCurve, InsertEffect, SwingGrid, registry};
use ff_engine::{Request, SessionHandle};
use ff_ui::{App, Palette, UiOptions};
use roll::{execute, session};
use tempfile::TempDir;

type Window = Harness<'static, Option<App>>;

fn parse_line(line: &str) -> anyhow::Result<Request> {
    let words: Vec<_> = line.split_whitespace().collect();
    let spec = registry()
        .iter()
        .filter(|spec| words.starts_with(&spec.name.split_whitespace().collect::<Vec<_>>()))
        .max_by_key(|spec| spec.name.len())
        .ok_or_else(|| anyhow::anyhow!("not a command: {line}"))?;
    let count = spec.name.split_whitespace().count();
    Ok(Command::parse_text(spec.name, &words[count..])?.into())
}

fn window(handle: &SessionHandle) -> Window {
    let handle = handle.clone();
    Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                let options = UiOptions {
                    parse_line,
                    controller: None,
                };
                app.get_or_insert_with(|| App::new(ui.ctx(), handle.clone(), options))
                    .show(ui);
            },
            None,
        )
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-stereo.flac")
}

fn saved_audio_session() -> (TempDir, SessionHandle) {
    let dir = tempfile::tempdir().expect("temp dir");
    let handle = session();
    execute(
        &handle,
        "save",
        &[dir.path().join("song.ffp").to_str().expect("path")],
    );
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "note add", &["t1", "C4", "0", "1", "--vel", "110"]);
    execute(&handle, "note add", &["t1", "E4", "1", "1", "--vel", "100"]);
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().expect("fixture"), "--length", "4"],
    );
    (dir, handle)
}

fn press(ui: &mut Window, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn click_at(ui: &mut Window, pos: Pos2, count: usize) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
    for _ in 0..count {
        for pressed in [true, false] {
            ui.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            ui.step();
        }
    }
    ui.step();
}

fn drag_vertical(ui: &mut Window, from: Pos2, dy: f32, modifiers: Modifiers) {
    let to = from + vec2(0.0, dy);
    ui.event(Event::PointerMoved(from));
    ui.step();
    if modifiers != Modifiers::NONE {
        ui.event(Event::ModifiersChanged(modifiers));
    }
    ui.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    ui.step();
    ui.event(Event::PointerMoved(to));
    ui.step();
    ui.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers,
    });
    if modifiers != Modifiers::NONE {
        ui.event(Event::ModifiersChanged(Modifiers::NONE));
    }
    ui.run_steps(2);
}

fn audio_clip_rect(ui: &Window) -> Rect {
    let palette = Palette::default();
    let fill = palette.mix(palette.track_colour("t2"), 0.28);
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
            _ => None,
        })
        .expect("audio clip body in arrangement")
}

fn midi_clip_rect(ui: &Window) -> Rect {
    let palette = Palette::default();
    let fill = palette.mix(palette.track_colour("t1"), 0.28);
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
            _ => None,
        })
        .expect("midi clip body in arrangement")
}

fn playhead_x_in(ui: &Window, rect: Rect) -> Option<f32> {
    let accent = Palette::default().accent();
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::LineSegment {
                points: [a, b],
                stroke,
            } if clipped.clip_rect == rect
                && (a.x - b.x).abs() < 0.01
                && (stroke.width - 1.5).abs() < 0.01
                && stroke.color == accent =>
            {
                Some(a.x)
            }
            _ => None,
        })
}

#[test]
fn shift_tab_opens_detail_drawer_and_toggles_between_clip_and_device_views() {
    let (_dir, handle) = saved_audio_session();
    let mut ui = window(&handle);
    assert!(ui.query_by_label("MIDI clip c1").is_none());
    assert!(ui.query_by_label("Oscillator waveform").is_none());

    // Shift+Tab opens the Detail drawer when closed (Clip View by default).
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    ui.get_by_label("MIDI clip c1");
    ui.get_by_label("Bar 1 (0)");
    assert_eq!(ui.query_all_by_label("4 beats").count(), 2); // Length and Span
    ui.get_by_label("2"); // note count
    assert!(ui.query_by_label("Oscillator waveform").is_none());

    // Shift+Tab switches to Device View.
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    ui.get_by_label("Oscillator waveform");
    ui.get_by_label("Collapse Instrument");
    ui.get_by_label("Add effect…");
    assert!(ui.query_by_label("MIDI clip c1").is_none());

    // Shift+Tab switches back to Clip View.
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    ui.get_by_label("MIDI clip c1");
    assert!(ui.query_by_label("Oscillator waveform").is_none());

    // I closes the open Detail drawer, and pressing I again opens Device View.
    press(&mut ui, Modifiers::NONE, Key::I);
    assert!(ui.query_by_label("MIDI clip c1").is_none());
    assert!(ui.query_by_label("Oscillator waveform").is_none());
    press(&mut ui, Modifiers::NONE, Key::I);
    ui.get_by_label("Oscillator waveform");
}

fn drawer_edge(ui: &Window) -> Pos2 {
    // The grab handle sits just above the tabs in both modes.
    let top = ui.get_by_label("Clip").rect().top();
    egui::pos2(470.0, top - 6.0)
}

fn assert_near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() <= 1.0, "{actual} vs {expected}");
}

#[test]
fn detail_tabs_resize_and_restore_their_own_heights() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drawer-height");
    let device_path = dir.path().join("drawer-height.device");
    let handle = session();
    let make_window = || {
        let path = path.clone();
        roll::frame_with(&handle, move |app| app.with_drawer_state(path.clone()))
    };
    let mut ui = make_window();
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    let clip_default = drawer_edge(&ui);
    press(&mut ui, Modifiers::ALT, Key::ArrowUp);
    let clip_resized = drawer_edge(&ui);
    assert_near(clip_default.y - clip_resized.y, 24.0);
    let clip_saved = fs::read_to_string(&path).unwrap();
    assert!(!device_path.exists());

    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    let device_default = drawer_edge(&ui);
    assert!((24.0..=32.0).contains(&(device_default.y - clip_default.y)));
    drag_vertical(&mut ui, device_default, -64.0, Modifiers::NONE);
    let device_resized = drawer_edge(&ui);
    assert_near(device_default.y - device_resized.y, 64.0);
    assert_eq!(fs::read_to_string(&path).unwrap(), clip_saved);
    let device_saved = fs::read_to_string(&device_path).unwrap();

    ui.get_by_label("Clip").click();
    ui.run_steps(2);
    assert_near(drawer_edge(&ui).y, clip_resized.y);
    ui.get_by_label("Device").click();
    ui.run_steps(2);
    assert_near(drawer_edge(&ui).y, device_resized.y);
    drop(ui);

    let mut reopened = make_window();
    assert!(reopened.query_by_label("Clip").is_none());
    press(&mut reopened, Modifiers::SHIFT, Key::Tab);
    assert_near(drawer_edge(&reopened).y, clip_resized.y);
    press(&mut reopened, Modifiers::SHIFT, Key::Tab);
    assert_near(drawer_edge(&reopened).y, device_resized.y);
    press(&mut reopened, Modifiers::ALT, Key::ArrowDown);
    assert_near(drawer_edge(&reopened).y - device_resized.y, 24.0);
    assert_ne!(fs::read_to_string(&device_path).unwrap(), device_saved);
    assert_eq!(fs::read_to_string(&path).unwrap(), clip_saved);
}

#[test]
fn switching_detail_tabs_cancels_a_resize_in_progress() {
    let handle = session();
    let mut ui = window(&handle);
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    let clip_edge = drawer_edge(&ui);
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    let device_edge = drawer_edge(&ui);
    press(&mut ui, Modifiers::SHIFT, Key::Tab);

    ui.event(Event::PointerMoved(clip_edge));
    ui.step();
    let mouse = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    ui.event(mouse(clip_edge, true));
    ui.step();
    let to = clip_edge - vec2(0.0, 40.0);
    ui.event(Event::PointerMoved(to));
    ui.run_steps(2);
    assert_near(drawer_edge(&ui).y, to.y);

    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    assert_near(drawer_edge(&ui).y, device_edge.y);
    ui.event(mouse(to, false));
    ui.run_steps(2);
    assert_near(drawer_edge(&ui).y, device_edge.y);
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    assert_near(drawer_edge(&ui).y, clip_edge.y);
}

#[test]
fn default_device_view_fits_a_wide_eq_and_one_row_of_band_buttons() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = window(&handle);
    press(&mut ui, Modifiers::NONE, Key::I);
    ui.set_size(vec2(1100.0, 600.0)).run();
    let graph = ui.get_by_label("EQ band frequencies and gains").rect();
    assert!(graph.width() >= 350.0, "EQ canvas: {graph:?}");
    let first = ui.get_by_label("Band 1").rect();
    let mut previous = graph;
    for i in 1..=8 {
        let band = ui.get_by_label(&format!("Band {i}")).rect();
        assert_near(band.top(), first.top());
        assert!(band.left() >= previous.right());
        previous = band;
    }
    ui.get_by_label("Band 2").click();
    ui.run();
    let shape = ui
        .get(By::new().label("Band shape").role(Role::ComboBox))
        .rect();
    assert!(previous.right() <= shape.right());
    let selector_bottom = first.bottom();
    for label in ["Band shape", "Frequency", "Gain", "Q"] {
        let control = ui
            .get(By::new().label(label).role(if label == "Band shape" {
                Role::ComboBox
            } else {
                Role::Slider
            }))
            .rect();
        assert!(control.top() >= selector_bottom);
        assert!(control.bottom() <= graph.bottom());
    }
}

#[test]
fn dragging_device_view_taller_grows_the_eq_plot() {
    let handle = session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    let mut ui = window(&handle);
    press(&mut ui, Modifiers::NONE, Key::I);
    let graph = |ui: &Window| ui.get_by_label("EQ band frequencies and gains").rect();
    let compact = graph(&ui);
    assert!(compact.height() >= 116.0);

    let edge = drawer_edge(&ui);
    drag_vertical(&mut ui, edge, -64.0, Modifiers::NONE);
    let tall = graph(&ui);
    assert_near(tall.height() - compact.height(), 64.0);
    assert_near(tall.bottom(), compact.bottom());
}

#[test]
fn double_clicking_audio_clip_opens_clip_view_and_live_switching_updates_midi_summary() {
    let (_dir, handle) = saved_audio_session();
    let mut ui = window(&handle);
    let audio_pos = audio_clip_rect(&ui).center();
    click_at(&mut ui, audio_pos, 2);
    ui.get_by_label("Audio clip c2");
    ui.get_by_label("Audio waveform");

    // Clicking the MIDI clip while Clip View is open updates live to Piano Roll + MIDI summary.
    let midi_pos = midi_clip_rect(&ui).center();
    click_at(&mut ui, midi_pos, 1);
    ui.get_by_label("MIDI clip c1");
    ui.get_by_label("Bar 1 (0)");
    ui.get_by_label("×1");
    ui.get_by_label("2");
    assert!(ui.query_by_label("Audio clip c2").is_none());

    // Mute toggle inside MIDI properties summary edits the clip in one undo step.
    let depth = handle.status().undo_depth;
    ui.get_by_label("Off").click();
    ui.run_steps(2);
    assert!(handle.snapshot().clip("c1").unwrap().1.muted());
    assert_eq!(handle.status().undo_depth, depth + 1);
    ui.get_by_label("Muted");

    // Clicking back to the audio clip updates Clip View live to Audio Clip View.
    let audio_pos = audio_clip_rect(&ui).center();
    click_at(&mut ui, audio_pos, 1);
    ui.get_by_label("Audio clip c2");
    assert!(ui.query_by_label("MIDI clip c1").is_none());
}

#[test]
fn value_pills_support_drag_fine_step_escape_cancel_double_click_reset_and_exact_prompt() {
    let (_dir, handle) = saved_audio_session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    execute(&handle, "track insert add", &["t1", "compressor"]);
    let mut ui = window(&handle);

    // Open Device View -> EQ.
    press(&mut ui, Modifiers::ALT, Key::E);
    ui.get_by_label("Band 2").click();
    ui.run();

    // 1. Logarithmic drag on EQ Frequency pill: drag up 32px -> higher frequency in 1 undo step.
    let freq_before = || {
        let project = handle.snapshot();
        let InsertEffect::Eq { bands } = project.tracks()[0].inserts()[0].effect() else {
            panic!("eq");
        };
        bands[1].frequency_hz
    };
    let initial_hz = freq_before();
    let depth = handle.status().undo_depth;
    let freq_pos = ui.get_by_label("160 Hz").rect().center();
    drag_vertical(&mut ui, freq_pos, -44.0, Modifiers::NONE);
    let coarse_hz = freq_before();
    assert!(coarse_hz > initial_hz * 1.5, "coarse_hz={coarse_hz}");
    assert_eq!(handle.status().undo_depth, depth + 1);

    // 2. Shift fine drag advances much less than unshifted drag.
    let freq_pos = ui.get_by_label(&format!("{coarse_hz} Hz")).rect().center();
    drag_vertical(&mut ui, freq_pos, -44.0, Modifiers::SHIFT);
    let fine_hz = freq_before();
    assert!(fine_hz > coarse_hz);
    assert!(
        (fine_hz - coarse_hz) < (coarse_hz - initial_hz) * 0.5,
        "fine delta {} should be smaller than coarse delta {}",
        fine_hz - coarse_hz,
        coarse_hz - initial_hz
    );
    assert_eq!(handle.status().undo_depth, depth + 2);

    // 3. Double-click on EQ Frequency pill resets to Band 2 default (160 Hz) cleanly without leaving prompt open.
    let freq_pos = ui.get_by_label(&format!("{fine_hz} Hz")).rect().center();
    click_at(&mut ui, freq_pos, 2);
    assert!((freq_before() - 160.0).abs() < 1e-6);
    assert_eq!(handle.status().undo_depth, depth + 3);
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());

    // 4. Single-click opens exact-value command prompt and submitting edits the band.
    let freq_pos = ui.get_by_label("160 Hz").rect().center();
    click_at(&mut ui, freq_pos, 1);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("track insert eq t1 i1 2 --frequency-hz 160"),
    );
    ui.event(Event::Text("1000".into()));
    ui.step();
    press(&mut ui, Modifiers::NONE, Key::Enter);
    assert!((freq_before() - 1000.0).abs() < 1e-6);
    assert_eq!(handle.status().undo_depth, depth + 4);

    // 5. Escape mid-drag cancels without committing an undo step.
    let freq_pos = ui.get_by_label("1000 Hz").rect().center();
    ui.event(Event::PointerMoved(freq_pos));
    ui.event(Event::PointerButton {
        pos: freq_pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    ui.event(Event::PointerMoved(freq_pos + vec2(0.0, -50.0)));
    ui.step();
    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.event(Event::PointerButton {
        pos: freq_pos + vec2(0.0, -50.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    assert!((freq_before() - 1000.0).abs() < 1e-6);
    assert_eq!(handle.status().undo_depth, depth + 4);
}

fn audio_clip(handle: &SessionHandle, id: &str) -> ff_core::AudioClip {
    handle
        .snapshot()
        .clip(id)
        .expect("clip exists")
        .1
        .audio()
        .expect("audio clip")
        .clone()
}

#[test]
fn full_audio_clip_view_edits_all_controls_and_resets_defaults() {
    let (_dir, handle) = saved_audio_session();
    let mut ui = window(&handle);
    let audio_pos = audio_clip_rect(&ui).center();
    click_at(&mut ui, audio_pos, 2);
    ui.get_by_label("Audio clip c2");

    // Source tempo: clear to Native via double-click, drag from Native -> BPM, then reset again.
    let tempo_pos = ui.get_by_label("Source tempo").rect().center();
    click_at(&mut ui, tempo_pos, 2);
    assert_eq!(audio_clip(&handle, "c2").source_tempo(), None);
    ui.get_by_label("Native");
    let tempo_pos = ui.get_by_label("Source tempo").rect().center();
    drag_vertical(&mut ui, tempo_pos, -16.0, Modifiers::NONE);
    let bpm = audio_clip(&handle, "c2")
        .source_tempo()
        .expect("source tempo set");
    assert!(bpm > 120.0);
    let tempo_pos = ui.get_by_label("Source tempo").rect().center();
    click_at(&mut ui, tempo_pos, 2);
    assert_eq!(audio_clip(&handle, "c2").source_tempo(), None);
    ui.get_by_label("Native");

    // Fade curve cycle button.
    assert_eq!(audio_clip(&handle, "c2").curve(), FadeCurve::EqualPower);
    ui.get_by_label("equal_power").click();
    ui.run_steps(2);
    assert_eq!(audio_clip(&handle, "c2").curve(), FadeCurve::Linear);
    ui.get_by_label("linear");

    // Swing: drag amount pill upward, then toggle grid button 1/16 -> 1/8.
    let swing_pos = ui.get_by_label("Swing").rect().center();
    drag_vertical(&mut ui, swing_pos, -16.0, Modifiers::NONE);
    let swing = audio_clip(&handle, "c2").swing().expect("swing enabled");
    assert_eq!(swing.grid, SwingGrid::Sixteenth);
    assert!(swing.amount > 0.0);
    ui.get_by_label("1/16").click();
    ui.run_steps(2);
    assert_eq!(
        audio_clip(&handle, "c2").swing().unwrap().grid,
        SwingGrid::Eighth
    );

    // Scroll left controls down to test Loops pill drag and Mute toggle.
    let controls_center = ui.get_by_label("Gain").rect().center();
    ui.hover_at(controls_center);
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -180.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    ui.run_steps(3);
    let loops_pos = ui.get_by_label("×1").rect().center();
    drag_vertical(&mut ui, loops_pos, -16.0, Modifiers::NONE);
    assert!(handle.snapshot().clip("c2").unwrap().1.loops() >= 2);

    ui.get_by_label("Off").click();
    ui.run_steps(2);
    assert!(handle.snapshot().clip("c2").unwrap().1.muted());
    ui.get_by_label("Muted");
}

#[test]
fn audio_clip_waveform_shows_live_playhead_across_repeats_and_supports_zoom_pan_and_fit() {
    let (_dir, handle) = saved_audio_session();
    execute(&handle, "clip loop", &["c2", "2"]); // 4-beat pass repeated twice (beats 0..8).
    let mut ui = window(&handle);
    let audio_pos = audio_clip_rect(&ui).center();
    click_at(&mut ui, audio_pos, 2);

    let wave_rect = ui.get_by_label("Audio waveform").rect();
    // Seek to beat 1 (quarter through first pass).
    execute(&handle, "seek", &["1"]);
    ui.step();
    let x_pass1 = playhead_x_in(&ui, wave_rect).expect("playhead in first pass");
    let expected_quarter = wave_rect.left() + 1.0 + (wave_rect.width() - 2.0) * 0.25;
    assert!(
        (x_pass1 - expected_quarter).abs() < 2.0,
        "x_pass1={x_pass1}, expected={expected_quarter}"
    );

    // Seek to beat 5 (quarter through second pass -> maps to exact same x in displayed pass!).
    execute(&handle, "seek", &["5"]);
    ui.step();
    let x_pass2 = playhead_x_in(&ui, wave_rect).expect("playhead mapped from repeat pass");
    assert!(
        (x_pass2 - x_pass1).abs() < 0.5,
        "repeat pass should map to same x: pass1={x_pass1}, pass2={x_pass2}"
    );

    // Zoom in with Ctrl+= (2× around center): playhead at 0.25 of pass now moves to the left edge!
    press(&mut ui, Modifiers::CTRL, Key::Equals);
    let x_zoomed = playhead_x_in(&ui, wave_rect).expect("playhead after Ctrl+= zoom");
    assert!(
        x_zoomed < x_pass1 - 20.0,
        "zooming around center should push beat 1 left: before={x_pass1}, after={x_zoomed}"
    );

    // Ctrl+wheel zooms further in, wheel pans, and double-click resets back to fit!
    ui.hover_at(wave_rect.center());
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 2.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::CTRL,
    });
    ui.step();
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, -3.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    ui.step();

    // Double-click waveform resets zoom to fit so playhead returns to x_pass1.
    click_at(&mut ui, wave_rect.center(), 2);
    let x_fit = playhead_x_in(&ui, wave_rect).expect("playhead after double-click fit");
    assert!(
        (x_fit - x_pass1).abs() < 1.0,
        "double-click should fit: pass1={x_pass1}, fit={x_fit}"
    );

    // Ctrl+- when already at 1× stays clamped cleanly without panicking.
    press(&mut ui, Modifiers::CTRL, Key::Minus);
    let x_clamped = playhead_x_in(&ui, wave_rect).expect("playhead clamped at 1x");
    assert!((x_clamped - x_pass1).abs() < 1.0);
    // Keep clip color invariant check clean (no unused Color32 warning).
    let _ = Color32::TRANSPARENT;
}

fn drag_and_cancel_after<F>(ui: &mut Window, from: Pos2, dy: f32, check: F)
where
    F: FnOnce(&Window),
{
    let to = from + vec2(0.0, dy);
    ui.event(Event::PointerMoved(from));
    ui.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    ui.event(Event::PointerMoved(to));
    ui.step();
    check(ui);
    press(ui, Modifiers::NONE, Key::Escape);
    ui.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.step();
}

#[test]
fn audio_clip_waveform_previews_gain_and_fade_mid_drag_and_matches_dsp_exponential_curve() {
    let (_dir, handle) = saved_audio_session();
    let mut ui = window(&handle);
    let audio_pos = audio_clip_rect(&ui).center();
    click_at(&mut ui, audio_pos, 2);

    let wave_rect = ui.get_by_label("Audio waveform").rect();
    let ink = Palette::default().track_colour("t2");
    let max_wave_height = |ui: &Window| -> f32 {
        ui.output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment {
                    points: [a, b],
                    stroke,
                } if wave_rect.contains(*a) && (a.x - b.x).abs() < 0.01 && stroke.color == ink => {
                    Some((b.y - a.y).abs())
                }
                _ => None,
            })
            .fold(0.0_f32, f32::max)
    };
    let fade_paths = |ui: &Window| -> Vec<Vec<Pos2>> {
        ui.output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Path(path) if wave_rect.contains_rect(clipped.clip_rect) => {
                    Some(path.points.clone())
                }
                _ => None,
            })
            .collect()
    };

    // 1. Mid-drag on Gain pill previews reduced waveform amplitude before pointer release.
    let height_before = max_wave_height(&ui);
    assert!(height_before > 10.0, "expected audible waveform height");
    let gain_from = ui.get_by_label("+0.00 dB").rect().center();
    drag_and_cancel_after(&mut ui, gain_from, 96.0, |ui| {
        let height_preview = max_wave_height(ui);
        assert!(
            height_preview < height_before * 0.5,
            "expected mid-drag gain preview to shrink waveform: before={height_before}, preview={height_preview}"
        );
    });

    // 2. Mid-drag on Fade in pill previews fade overlay curve before pointer release.
    assert_eq!(fade_paths(&ui).len(), 0);
    let fade_from = ui.get_by_label("Fade in").rect().center();
    drag_and_cancel_after(&mut ui, fade_from, -32.0, |ui| {
        assert!(
            !fade_paths(ui).is_empty(),
            "expected mid-drag Fade in preview to draw fade overlay inside waveform"
        );
    });

    // 3. Exponential fade curve overlay matches ff_dsp::fade_gain at midpoint (t = 0.5).
    execute(
        &handle,
        "audio fade",
        &["c2", "--in", "4", "--curve", "exponential"],
    );
    ui.step();
    let paths = fade_paths(&ui);
    assert_eq!(paths.len(), 1, "expected one exponential fade-in overlay");
    let pts = &paths[0];
    let bottom = pts[0].y;
    let top = pts.last().expect("fade end").y;
    let mid = pts[pts.len() / 2].y;
    let actual_mid_gain = (bottom - mid) / (bottom - top);
    let expected_mid_gain = ff_dsp::fade_gain(FadeCurve::Exponential, 0.5);
    assert!(
        (actual_mid_gain - expected_mid_gain).abs() < 0.01,
        "exponential fade midpoint mismatch: actual={actual_mid_gain}, expected={expected_mid_gain}"
    );
}
