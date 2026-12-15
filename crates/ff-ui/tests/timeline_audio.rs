//! Audio timeline gestures and painting through a device-free window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "only the session command and frame helpers are needed"
)]
mod roll;

use std::{fs, path::PathBuf};

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect,
    Role, Shape, pos2, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Command, Ticks, TrackKind};
use ff_engine::SessionHandle;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};
use tempfile::TempDir;

type Window = Harness<'static, Option<App>>;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-stereo.flac")
}

fn saved_session() -> (TempDir, SessionHandle) {
    let dir = tempfile::tempdir().expect("test project directory");
    let handle = session();
    execute(
        &handle,
        "save",
        &[dir.path().join("song.ffp").to_str().expect("test path")],
    );
    (dir, handle)
}

fn press(ui: &mut Window, modifiers: Modifiers, key: Key) {
    ui.key_press_modifiers(modifiers, key);
    ui.step();
}

fn click(ui: &mut Window, pos: Pos2) {
    ui.event(Event::PointerMoved(pos));
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        ui.step();
    }
    ui.step();
}

fn wav_fixture(dir: &TempDir, samples: u32) -> PathBuf {
    let path = dir.path().join("source.wav");
    let mut wav = b"RIFF".to_vec();
    wav.extend((samples + 36).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000_u32.to_le_bytes().repeat(2));
    wav.extend(b"\x01\0\x08\0data");
    wav.extend(samples.to_le_bytes());
    wav.resize(wav.len() + samples as usize, 128);
    fs::write(&path, wav).expect("test wav");
    path
}

fn waveform_lines(ui: &Window, rect: Rect, colour: Color32) -> usize {
    ui.output()
        .shapes
        .iter()
        .filter(|clipped| {
            matches!(&clipped.shape, Shape::LineSegment { points: [a, b], stroke }
            if clipped.clip_rect == rect && a.x.to_bits() == b.x.to_bits() && stroke.color == colour)
        })
        .count()
}

fn audio_rects(ui: &Window, fill: Color32) -> impl Iterator<Item = Rect> + '_ {
    ui.output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
            _ => None,
        })
}

fn audio_rect(ui: &Window) -> Rect {
    let palette = Palette::default();
    audio_rects(ui, palette.mix(palette.track_colour("t2"), 0.28))
        .next()
        .expect("t2 audio clip body")
}

#[test]
fn paints_cached_waveform_and_replaces_it_with_a_missing_label() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--length", "1"],
    );
    execute(&handle, "clip loop", &["c1", "2"]);
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let colour = palette.track_colour("t2");
    let first = audio_rect(&ui);
    let repeat = audio_rects(&ui, palette.mix(colour, 0.16))
        .next()
        .expect("repeat audio body");
    for (rect, ink) in [(first, colour), (repeat, palette.mix(colour, 0.55))] {
        assert_eq!(
            (waveform_lines(&ui, rect, ink) as f32).to_bits(),
            rect.width().ceil().to_bits()
        );
    }

    fs::remove_file(dir.path().join("audio/tone-stereo.flac")).unwrap();
    execute(&handle, "audio gain", &["c1", "1"]);
    ui.step();
    assert_eq!(handle.status().missing_audio, ["audio/tone-stereo.flac"]);
    let label = ui.output().shapes.iter().find(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "missing")
    }).expect("missing clip label");
    assert_eq!(waveform_lines(&ui, label.clip_rect, colour), 0);
    assert!(audio_rects(&ui, palette.mix(colour, 0.28)).next().is_none());
}

#[test]
fn d_disables_and_dims_the_selected_audio_clip_then_restores_it() {
    let (_dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--length", "1"],
    );
    let mut ui = frame(&handle);
    let rect = audio_rect(&ui);
    click(&mut ui, rect.center());
    let palette = Palette::default();
    let colour = palette.track_colour("t2");
    assert!(waveform_lines(&ui, rect, colour) > 0);

    press(&mut ui, Modifiers::NONE, Key::Num0);
    assert!(handle.snapshot().clip("c1").unwrap().1.muted());
    assert_eq!(handle.snapshot().tracks()[1].clips().len(), 1);
    assert!(
        audio_rects(&ui, palette.mix(palette.mix(colour, 0.28), 0.35)).any(|body| body == rect)
    );
    assert_eq!(waveform_lines(&ui, rect, colour), 0);

    press(&mut ui, Modifiers::NONE, Key::Num0);
    assert!(!handle.snapshot().clip("c1").unwrap().1.muted());
    assert_eq!(audio_rect(&ui), rect);
    assert!(waveform_lines(&ui, rect, colour) > 0);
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

#[test]
fn audio_shortcuts_open_gain_prompt_and_enter_opens_audio_clip_view() {
    let (_dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::SHIFT, Key::A);
    assert_eq!(
        handle.snapshot().track("t2").unwrap().kind(),
        TrackKind::Audio
    );
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--track", "t2"],
    );
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get(By::new().role(Role::TextInput).value("audio gain c1 0"));
    press(&mut ui, Modifiers::NONE, Key::Escape);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    ui.get_by_label("Audio clip c1");
    ui.get_by_label("Audio waveform");
    ui.get_by_label("bar 1  c1");
}

#[test]
fn a_click_targets_the_audio_clip_even_when_two_share_a_bar() {
    let (_dir, handle) = saved_session();
    let path = fixture();
    let file = path.to_str().unwrap();
    execute(&handle, "audio import", &[file, "--length", "1"]);
    execute(
        &handle,
        "audio import",
        &[file, "--track", "t2", "--start", "1", "--length", "1"],
    );
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let pos = audio_rects(&ui, palette.mix(palette.track_colour("t2"), 0.28))
        .nth(1)
        .expect("second audio clip")
        .center();
    click(&mut ui, pos);
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get(By::new().role(Role::TextInput).value("audio gain c2 0"));
    press(&mut ui, Modifiers::NONE, Key::Escape);
    press(&mut ui, Modifiers::NONE, Key::Delete);
    assert!(handle.snapshot().clip("c1").is_ok());
    assert!(handle.snapshot().clip("c2").is_err());
}

#[test]
fn pitch_shows_on_the_clip_and_steps_to_both_limits() {
    let (_dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--length", "8"],
    );
    execute(&handle, "audio pitch", &["c1", "-2", "--cents", "15"]);
    let mut ui = frame(&handle);
    let center = audio_rect(&ui).center();
    click(&mut ui, center);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    ui.get_by_label("-2 st");
    ui.get_by_label("+15 c");
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "tone-stereo -2 st +15 c")
    }));
    let pitch = || {
        handle
            .snapshot()
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .pitch_cents()
    };
    let pos = ui.get_by_label("-2 st").rect().center();
    drag_vertical(&mut ui, pos, -8.0, Modifiers::NONE);
    assert_eq!(pitch(), -85);
    ui.get_by_label("-1 st");
    ui.get_by_label("+15 c");
    for (initial, pill_label, dy, expected) in [
        (["11", "--cents", "40"], "+11 st", -24.0, 1200),
        (["-11", "--cents", "-40"], "-11 st", 24.0, -1200),
        (["11", "--cents", "50"], "-50 c", -240.0, 1200),
    ] {
        execute(
            &handle,
            "audio pitch",
            &[&["c1"], initial.as_slice()].concat(),
        );
        ui.step();
        let pos = ui.get_by_label(pill_label).rect().center();
        drag_vertical(&mut ui, pos, dy, Modifiers::NONE);
        assert_eq!(pitch(), expected);
    }
}

#[test]
fn sidebar_follows_the_audio_selection_and_edits_through_undoable_commands() {
    let (dir, handle) = saved_session();
    let path = fixture();
    let file = path.to_str().unwrap();
    execute(&handle, "audio import", &[file, "--length", "1"]);
    execute(
        &handle,
        "audio import",
        &[file, "--track", "t2", "--start", "1", "--length", "1"],
    );
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::NONE, Key::I);
    ui.get_by_label("Oscillator waveform");
    press(&mut ui, Modifiers::SHIFT, Key::Tab);

    let palette = Palette::default();
    let ink = palette.track_colour("t2");
    let clips: Vec<_> = audio_rects(&ui, palette.mix(ink, 0.28)).collect();
    click(&mut ui, clips[0].center());
    ui.get_by_label("Audio clip c1");
    assert!(ui.query_by_label("Oscillator waveform").is_none());
    click(&mut ui, clips[1].center());
    ui.get_by_label("Audio clip c2");
    let preview = ui.get_by_label("Audio waveform").rect();
    assert!(
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::LineSegment { points: [a, b], stroke }
                if preview.contains(*a) && a.x.to_bits() == b.x.to_bits() && stroke.color == ink)
        }),
        "expected cached waveform lines inside the audio clip view"
    );

    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    for (label, command) in [
        ("+0.00 dB", "audio gain c2 0"),
        ("0.000 s", "audio offset c2 0"),
    ] {
        let point = ui.get_by_label(label).rect().center();
        click(&mut ui, point);
        ui.get(By::new().role(Role::TextInput).value(command));
        press(&mut ui, Modifiers::NONE, Key::Escape);
    }
    assert_eq!(handle.status().undo_depth, depth);
    let gain_pos = ui.get_by_label("+0.00 dB").rect().center();
    drag_vertical(&mut ui, gain_pos, -8.0, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let offset_pos = ui.get_by_label("0.000 s").rect().center();
    drag_vertical(&mut ui, offset_pos, -8.0, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, depth + 2);
    let edited = handle.snapshot();
    assert_eq!(edited.clip("c1").unwrap().1, before.clip("c1").unwrap().1);
    press(&mut ui, Modifiers::CTRL, Key::Z);
    ui.get_by_label("0.000 s");
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot(), before);
    execute(&handle, "audio gain", &["c2", "1"]);
    execute(&handle, "audio offset", &["c2", "0.02"]);
    assert_eq!(handle.snapshot(), edited);

    fs::remove_file(dir.path().join("audio/tone-stereo.flac")).unwrap();
    execute(&handle, "audio gain", &["c2", "2"]);
    ui.step();
    ui.get_by_label("Missing media");
    assert!(ui.query_by_label("Audio waveform").is_none());
    ui.get_by_label("+2.00 dB");

    let notes = ui.get_by_label_contains("t1 ").rect().center();
    click(&mut ui, notes);
    assert!(ui.query_by_label("Audio clip c2").is_none());
    press(&mut ui, Modifiers::SHIFT, Key::Tab);
    ui.get_by_label("Oscillator waveform");
    press(&mut ui, Modifiers::SHIFT, Key::Tab);

    // Move the timeline cursor past both clips before switching back to the audio track.
    press(&mut ui, Modifiers::NONE, Key::ArrowRight);
    let audio = ui.get_by_label_contains("t2 ").rect().center();
    click(&mut ui, audio);
    ui.get_by_label("No audio clip selected");
    assert!(ui.query_by_label("Audio waveform").is_none());
}

#[test]
fn source_start_steps_stop_before_the_end_of_a_short_file() {
    let (dir, handle) = saved_session();
    let path = wav_fixture(&dir, 800); // 0.100 s at 8 kHz.
    execute(&handle, "audio import", &[path.to_str().unwrap()]);
    let mut ui = frame(&handle);
    let body = audio_rect(&ui).center();
    click(&mut ui, body);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    let depth = handle.status().undo_depth;

    let offset_pos = ui.get_by_label("0.000 s").rect().center();
    drag_vertical(&mut ui, offset_pos, -120.0, Modifiers::NONE);
    assert_eq!(handle.status().undo_depth, depth + 1);
    let clamped = handle
        .snapshot()
        .clip("c1")
        .unwrap()
        .1
        .audio()
        .unwrap()
        .offset();
    assert!(clamped > 0.08 && clamped < 0.1, "clamped offset: {clamped}");

    let before = handle.snapshot();
    let endpoint = Command::parse_text("audio offset", &["c1", "0.1"]).unwrap();
    assert_eq!(
        handle.execute(endpoint.into()).result.unwrap_err().code,
        "invalid_offset"
    );
    let offset_pos = ui.get_by_label("Source start").rect().center();
    drag_vertical(&mut ui, offset_pos, -40.0, Modifiers::NONE);
    assert_eq!(
        handle.snapshot(),
        before,
        "dragging past the end of the source file must not edit the clip"
    );
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn trim_keys_change_start_length_and_source_offset_in_one_undo_step() {
    let (dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::SHIFT, Key::A);
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 32_000).to_str().unwrap(), "--track", "t2"],
    );
    let depth = handle.status().undo_depth;
    let trim = Modifiers::ALT | Modifiers::SHIFT;
    press(&mut ui, trim, Key::ArrowLeft);
    ui.get_by_label_contains("trim");
    assert_eq!(handle.status().undo_depth, depth);

    press(&mut ui, trim, Key::ArrowRight);
    assert_audio_span(&handle, 4.0, 4.0, 2.0);
    assert_eq!(handle.status().undo_depth, depth + 1);
    press(&mut ui, trim, Key::ArrowRight);
    assert_eq!(handle.status().undo_depth, depth + 1);
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_audio_span(&handle, 0.0, 8.0, 0.0);
}

#[test]
fn off_grid_clip_can_extend_left_to_exactly_zero_source_offset() {
    let (dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::SHIFT, Key::A);
    execute(&handle, "tempo set", &["120"]);
    execute(
        &handle,
        "audio import",
        &[
            wav_fixture(&dir, 32_000).to_str().unwrap(),
            "--track",
            "t2",
            "--start",
            "8.001041666666667",
        ],
    );
    execute(&handle, "audio offset", &["c1", "2"]);
    for _ in 0..3 {
        press(&mut ui, Modifiers::NONE, Key::ArrowRight);
    }
    assert_audio_span(&handle, 8.001_041_666_666_667, 8.0, 2.0);
    let depth = handle.status().undo_depth;
    press(&mut ui, Modifiers::ALT | Modifiers::SHIFT, Key::ArrowLeft);
    assert_audio_span(&handle, 4.001_041_666_666_667, 12.0, 0.0);
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn repeated_trims_round_trip_to_zero_source_offset_at_100_bpm() {
    let (dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::SHIFT, Key::A);
    execute(&handle, "tempo set", &["100"]);
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 80_000).to_str().unwrap(), "--track", "t2"],
    );
    let length = handle.snapshot().clip("c1").unwrap().1.length().beats();
    let depth = handle.status().undo_depth;
    let trim = Modifiers::ALT | Modifiers::SHIFT;
    for _ in 0..3 {
        press(&mut ui, trim, Key::ArrowRight);
    }
    assert_eq!(handle.status().undo_depth, depth + 3);
    for _ in 0..3 {
        press(&mut ui, trim, Key::ArrowLeft);
    }
    assert_audio_span(&handle, 0.0, length, 0.0);
    assert_eq!(handle.status().undo_depth, depth + 6);
}

#[test]
fn left_edge_trim_preserves_the_end_of_a_right_trimmed_clip() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 32_000).to_str().unwrap()],
    );
    execute(&handle, "clip span", &["c1", "4"]);
    let mut ui = frame(&handle);
    let clip = audio_rect(&ui);
    let from = pos2(clip.left() + 2.0, clip.center().y);
    let to = from + vec2(clip.width() / 2.0, 0.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::CTRL,
    };
    let depth = handle.status().undo_depth;
    for event in [
        Event::PointerMoved(from),
        Event::ModifiersChanged(Modifiers::CTRL),
        button(from, true),
        Event::PointerMoved(to),
    ] {
        ui.event(event);
        ui.step();
    }
    assert_audio_span(&handle, 0.0, 8.0, 0.0);
    let end = || handle.snapshot().clip("c1").unwrap().1.end();
    assert_eq!(end(), Ticks::BAR);
    let correct_preview = ui.output().shapes.iter().any(|clipped| matches!(&clipped.shape,
        Shape::Rect(shape) if (shape.rect.left() - clip.center().x).abs() < 0.5 && (shape.rect.right() - clip.right()).abs() < 0.5
    ));
    ui.event(button(to, false));
    ui.step();
    assert_audio_span(&handle, 2.0, 6.0, 1.0);
    assert_eq!(
        end(),
        Ticks::BAR,
        "left trimming must not reveal trimmed audio"
    );
    assert!(correct_preview, "the preview must keep the same right edge");
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn corner_handles_preview_and_commit_one_fade_each() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 32_000).to_str().unwrap()],
    );
    let mut ui = frame(&handle);
    let center = audio_rect(&ui).center();
    click(&mut ui, center);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    let clip = audio_rect(&ui);
    let fade = |side: &str| {
        let project = handle.snapshot();
        let audio = project.clip("c1").unwrap().1.audio().unwrap();
        if side == "in" {
            audio.fade_in()
        } else {
            audio.fade_out()
        }
        .to_bits()
    };
    let depth = handle.status().undo_depth;
    for (index, (side, movement, modifiers, expected)) in [
        // With Ctrl, snap 1¾ beats to the nearest beat.
        ("in", 0.21875, Modifiers::CTRL, 2.0_f64),
        ("out", -0.9, Modifiers::NONE, 6.0),
    ]
    .into_iter()
    .enumerate()
    {
        let from = ui
            .get_by_label(&format!("Fade {side} handle"))
            .rect()
            .center();
        let to = from + vec2(clip.width() * movement, 0.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        ui.event(Event::PointerMoved(from));
        ui.step();
        assert_eq!(
            ui.output().platform_output.cursor_icon,
            egui::CursorIcon::ResizeHorizontal
        );
        ui.event(Event::ModifiersChanged(modifiers));
        ui.event(button(from, true));
        ui.step();
        ui.event(Event::PointerMoved(to));
        if modifiers.ctrl {
            ui.key_press_modifiers(Modifiers::CTRL, Key::ArrowUp);
            ui.event(Event::ModifiersChanged(modifiers));
        }
        ui.step();
        assert_eq!(fade(side), 0.0_f64.to_bits());
        assert_eq!(handle.status().undo_depth, depth + index);
        ui.event(button(to, false));
        ui.step();
        ui.event(Event::ModifiersChanged(Modifiers::NONE));
        ui.step();
        let actual = f64::from_bits(fade(side));
        assert!(
            (actual - expected).abs() < f64::EPSILON,
            "fade {side}: expected {expected} beats, got {actual}"
        );
        assert_eq!(handle.status().undo_depth, depth + index + 1);
    }
    for label in [
        "Fade in",
        "2 beats",
        "Fade out",
        "6 beats",
        "Curve",
        "equal_power",
        "Crossfade",
        "0 beats",
    ] {
        ui.get_by_label(label);
    }
    assert_audio_span(&handle, 0.0, 8.0, 0.0);
    execute(&handle, "undo", &[]);
    assert_eq!(fade("out"), 0.0_f64.to_bits());
    assert_eq!(fade("in"), 2.0_f64.to_bits());
    execute(&handle, "undo", &[]);
    assert_eq!(fade("in"), 0.0_f64.to_bits());
}

#[test]
fn a_crossfade_shows_only_at_the_joint_and_does_not_hide_a_drag_preview() {
    let (dir, handle) = saved_session();
    let wav = wav_fixture(&dir, 32_000);
    let path = wav.to_str().unwrap();
    execute(&handle, "audio import", &[path]);
    execute(
        &handle,
        "audio import",
        &[path, "--track", "t2", "--start", "8"],
    );
    execute(&handle, "audio crossfade", &["c2", "2"]);
    let mut ui = frame(&handle);
    let body = audio_rect(&ui);
    let curves = |ui: &Window| {
        ui.output()
            .shapes
            .iter()
            .filter(|clipped| clipped.clip_rect == body && matches!(clipped.shape, Shape::Path(_)))
            .count()
    };
    let joint = curves(&ui);
    assert!(joint > 0, "the outgoing half of the crossfade draws curves");

    let from = ui
        .get_all_by_label("Fade out handle")
        .next()
        .unwrap()
        .rect()
        .center();
    let to = from - vec2(body.width() / 2.0, 0.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(to),
    ] {
        ui.event(event);
        ui.step();
    }
    assert!(
        curves(&ui) > joint,
        "the stored fade previews even when the joint overrides it"
    );
    press(&mut ui, Modifiers::NONE, Key::Escape);
    ui.event(button(to, false));
    ui.step();
    execute(&handle, "clip move", &["c2", "12"]);
    ui.step();
    assert_eq!(curves(&ui), 0, "a gap deactivates the stored crossfade");
}

#[test]
fn ctrl_wheel_over_audio_zooms_without_editing_gain() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 32_000).to_str().unwrap(), "--start", "4"],
    );
    let mut ui = frame(&handle);
    let before = audio_rect(&ui);
    let status = handle.status();
    ui.hover_at(before.center());
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        modifiers: Modifiers::CTRL,
        source: MouseWheelSource::Wheel,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
    let zoomed = audio_rect(&ui);
    assert!(zoomed.width() > before.width());
    assert!((zoomed.center().x - before.center().x).abs() < 0.01);
    assert_eq!(handle.status().revision, status.revision);
    assert_eq!(handle.status().undo_depth, status.undo_depth);
}

#[test]
fn audio_gain_keys_step_the_selected_clip_with_one_undo_each() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 32_000).to_str().unwrap()],
    );
    let mut ui = frame(&handle);
    let point = audio_rect(&ui).center();
    ui.hover_at(point);
    ui.drag_at(point);
    ui.step();
    ui.drop_at(point);
    ui.run_steps(2);
    let depth = handle.status().undo_depth;
    let gain = || {
        handle
            .snapshot()
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .gain_db()
            .to_bits()
    };
    for (key, expected, undo_steps) in [
        (Key::ArrowUp, 1.0_f64, 1),
        (Key::ArrowDown, 0.0, 2),
        (Key::ArrowDown, -1.0, 3),
    ] {
        press(&mut ui, Modifiers::CTRL, key);
        assert_eq!(gain(), expected.to_bits());
        assert_eq!(handle.status().undo_depth, depth + undo_steps);
    }
    execute(&handle, "undo", &[]);
    assert_eq!(gain(), 0.0_f64.to_bits());
}

#[test]
fn audio_clip_paste_refuses_note_tracks_and_preserves_audio_settings() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[wav_fixture(&dir, 16_000).to_str().unwrap()],
    );
    execute(&handle, "track add", &["destination", "--audio"]);
    execute(&handle, "audio gain", &["c1", "-4"]);
    execute(&handle, "audio fade", &["c1", "--in", "0.5", "--out", "1"]);
    execute(&handle, "audio pitch", &["c1", "2", "--cents", "15"]);
    execute(
        &handle,
        "audio swing",
        &["c1", "--grid", "1/16", "--amount", "60"],
    );
    execute(&handle, "clip loop", &["c1", "2"]);
    let base = handle.status().undo_depth;
    let mut ui = frame(&handle);
    let clip = audio_rect(&ui);
    click(&mut ui, clip.center());
    ui.event(Event::Copy);
    ui.step();

    let x = clip.right() + clip.width() * 1.5;
    for lane in ["t1 ", "t3 "] {
        let y = ui.get_by_label_contains(lane).rect().center().y;
        click(&mut ui, pos2(x, y));
        press(&mut ui, Modifiers::CTRL, Key::V);
        if lane == "t1 " {
            ui.get_by_label_contains("t1 is a note track");
            assert_eq!(handle.status().undo_depth, base);
            assert!(handle.snapshot().clip("c2").is_err());
        }
    }
    let project = handle.snapshot();
    let original = project.clip("c1").unwrap().1;
    let (track, copy) = project.clip("c2").unwrap();
    assert_eq!(track.id(), "t3");
    assert_eq!(copy.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(copy.span(), original.span());
    assert_eq!(copy.audio(), original.audio());
    assert_eq!(handle.status().undo_depth, base + 1);
}

fn audio_range_fixture() -> (TempDir, SessionHandle, Window, Rect) {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[
            wav_fixture(&dir, 64_000).to_str().expect("wav path"),
            "--length",
            "12",
        ],
    );
    execute(&handle, "track add", &["destination", "--audio"]);
    execute(&handle, "audio offset", &["c1", "0.1"]);
    execute(&handle, "audio gain", &["c1", "-3"]);
    execute(&handle, "audio fade", &["c1", "--in", "1", "--out", "1"]);
    execute(&handle, "audio pitch", &["c1", "2", "--cents", "15"]);
    execute(
        &handle,
        "audio swing",
        &["c1", "--grid", "1/16", "--amount", "50"],
    );
    let ui = frame(&handle);
    let body = audio_rect(&ui);
    (dir, handle, ui, body)
}

fn drag_middle_audio_bar(ui: &mut Window, body: Rect) {
    let bar_w = body.width() / 3.0;
    let from = pos2(body.left() + bar_w + 2.0, body.center().y);
    let to = pos2(body.left() + 2.0 * bar_w + 2.0, body.center().y);
    for event in [
        Event::PointerMoved(from),
        Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerMoved(to),
        Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ] {
        ui.event(event);
        ui.step();
    }
}

fn assert_audio_slice(clip: &ff_core::Clip) {
    let audio = clip.audio().expect("audio slice");
    assert_eq!(clip.span(), Ticks::try_from(4.0).expect("four beats"));
    // At default 120 BPM, 4 beats = 2.0 source seconds -> offset = 0.1 + 2.0 = 2.1.
    assert!(
        (audio.offset() - 2.1).abs() < 1e-9,
        "offset {}",
        audio.offset()
    );
    assert!(audio.fade_in().abs() < f64::EPSILON);
    assert!(audio.fade_out().abs() < f64::EPSILON);
    assert_eq!(audio.source_tempo(), Some(120.0));
    assert_eq!(audio.pitch_cents(), 215);
    assert_eq!(audio.swing().expect("audio swing").amount, 50.0);
    assert!((audio.gain_db() - (-3.0)).abs() < f64::EPSILON);
}

#[test]
fn audio_time_range_split_mute_and_delete_preserve_audio_and_undo() {
    let (_dir, handle, mut ui, body) = audio_range_fixture();
    let before = handle.snapshot();
    let base = handle.status().undo_depth;

    // Ctrl+E splits both edges in one undo step.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::CTRL, Key::E);
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t2").unwrap().clips();
        assert_eq!(clips.len(), 3);
        assert!((clips[0].audio().unwrap().fade_in() - 1.0).abs() < f64::EPSILON);
        assert_audio_slice(&clips[1]);
        assert!((clips[2].audio().unwrap().fade_out() - 1.0).abs() < f64::EPSILON);
    }
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks(), before.tracks());

    // 0 isolates and mutes only the slice in one undo step.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::NONE, Key::Num0);
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t2").unwrap().clips();
        assert_eq!(clips.len(), 3);
        assert!(!clips[0].muted());
        assert!(clips[1].muted());
        assert!(!clips[2].muted());
    }
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks(), before.tracks());

    // Delete removes only the slice in one undo step.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::NONE, Key::Delete);
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t2").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].end(), Ticks::try_from(4.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
    }
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);
}

#[test]
fn audio_time_range_copy_cut_paste_and_duplicate_preserve_audio_and_undo() {
    let (_dir, handle, mut ui, body) = audio_range_fixture();
    let before = handle.snapshot();
    let base = handle.status().undo_depth;
    let bar_w = body.width() / 3.0;
    let t3_y = ui.get_by_label_contains("t3 ").rect().center().y;

    // Ctrl+C copies the slice without mutating the project, then Ctrl+V pastes on t3.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::CTRL, Key::C);
    assert_eq!(handle.status().undo_depth, base);
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    press(&mut ui, Modifiers::NONE, Key::Escape);
    click(&mut ui, pos2(body.right() + bar_w * 0.5, t3_y));
    press(&mut ui, Modifiers::CTRL, Key::V);
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let pasted = &project.track("t3").unwrap().clips()[0];
        assert_eq!(pasted.start(), Ticks::try_from(12.0).unwrap());
        assert_audio_slice(pasted);
    }
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.status().undo_depth, base);

    // Ctrl+X cuts the slice in one undo step, then Ctrl+V pastes it on t3.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::CTRL, Key::X);
    assert_eq!(handle.status().undo_depth, base + 1);
    assert_eq!(handle.snapshot().track("t2").unwrap().clips().len(), 2);
    click(&mut ui, pos2(body.right() + bar_w * 0.5, t3_y));
    press(&mut ui, Modifiers::CTRL, Key::V);
    assert_audio_slice(&handle.snapshot().track("t3").unwrap().clips()[0]);
    press(&mut ui, Modifiers::CTRL, Key::Z);
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks(), before.tracks());

    // Ctrl+D duplicates the slice immediately after selection end in one undo step.
    drag_middle_audio_bar(&mut ui, body);
    press(&mut ui, Modifiers::CTRL, Key::D);
    assert_eq!(handle.status().undo_depth, base + 1);
    {
        let project = handle.snapshot();
        let clips = project.track("t2").unwrap().clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].end(), Ticks::try_from(8.0).unwrap());
        assert_eq!(clips[1].start(), Ticks::try_from(8.0).unwrap());
        assert_audio_slice(&clips[1]);
    }
    press(&mut ui, Modifiers::CTRL, Key::Z);
    assert_eq!(handle.snapshot().tracks(), before.tracks());
    assert_eq!(handle.status().undo_depth, base);
}

fn assert_audio_span(handle: &SessionHandle, start: f64, length: f64, offset: f64) {
    let project = handle.snapshot();
    let (_, clip) = project.clip("c1").expect("imported clip");
    assert_eq!(clip.start(), Ticks::try_from(start).expect("start ticks"));
    assert_eq!(
        clip.length(),
        Ticks::try_from(length).expect("length ticks")
    );
    assert_eq!(
        clip.audio().expect("audio clip").offset().to_bits(),
        offset.to_bits()
    );
}
