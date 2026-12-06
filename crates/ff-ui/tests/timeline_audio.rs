//! Audio timeline gestures and painting through a device-free window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "only the session command and frame helpers are needed"
)]
mod roll;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use egui::{
    DroppedFile, DroppedFileHandle, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit,
    PointerButton, Rect, Role, Shape, pos2, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Ticks, TrackKind};
use ff_engine::SessionHandle;
use ff_ui::{App, Palette};
use roll::{execute, frame, session};
use tempfile::TempDir;

type Window = Harness<'static, Option<App>>;

#[derive(Debug)]
struct FileDrop(PathBuf);

impl DroppedFile for FileDrop {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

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

// Four seconds of 8-bit mono PCM: wide enough to trim a bar at 120 BPM.
fn long_fixture(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("long.wav");
    let samples = 32_000_u32;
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

fn waveform_lines(ui: &Window, rect: Rect) -> usize {
    let accent = Palette::default().accent();
    ui.output()
        .shapes
        .iter()
        .filter(|clipped| {
            matches!(&clipped.shape, Shape::LineSegment { points: [a, b], stroke }
            if clipped.clip_rect == rect && a.x.to_bits() == b.x.to_bits() && stroke.color == accent)
        })
        .count()
}

fn audio_rect(ui: &Window) -> Rect {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.fill == Palette::default().accent().gamma_multiply(0.2) => {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("low-alpha audio clip")
}

#[test]
fn paints_cached_waveform_and_replaces_it_with_a_missing_label() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--length", "1"],
    );
    let mut ui = frame(&handle);
    let rect = audio_rect(&ui);
    assert_eq!(
        (waveform_lines(&ui, rect) as f32).to_bits(),
        rect.width().ceil().to_bits()
    );

    fs::remove_file(dir.path().join("audio/tone-stereo.flac")).unwrap();
    execute(&handle, "clip length", &["c1", "8"]);
    ui.step();
    assert_eq!(handle.status().missing_audio, ["audio/tone-stereo.flac"]);
    let label = ui.output().shapes.iter().find(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "missing")
    }).expect("missing clip label");
    assert_eq!(waveform_lines(&ui, label.clip_rect), 0);
}

#[test]
fn audio_shortcuts_open_contextual_prompts_and_refuse_the_roll() {
    let (_dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::NONE, Key::Tab);
    press(&mut ui, Modifiers::NONE, Key::O);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("audio import --start 0 "),
    );
    press(&mut ui, Modifiers::NONE, Key::Escape);

    press(&mut ui, Modifiers::SHIFT, Key::A);
    assert_eq!(
        handle.snapshot().track("t2").unwrap().kind(),
        TrackKind::Audio
    );
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));
    press(&mut ui, Modifiers::NONE, Key::O);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("audio import --track t2 --start 0 "),
    );
    press(&mut ui, Modifiers::NONE, Key::Escape);
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--track", "t2"],
    );
    press(&mut ui, Modifiers::NONE, Key::G);
    ui.get(By::new().role(Role::TextInput).value("audio gain c1 0"));
    press(&mut ui, Modifiers::NONE, Key::Escape);
    press(&mut ui, Modifiers::NONE, Key::Enter);
    ui.get_by_label("c1 is an audio clip.");
    ui.get_by_label("bar 1  c1");
}

#[test]
fn trim_keys_change_start_length_and_source_offset_in_one_undo_step() {
    let (dir, handle) = saved_session();
    let mut ui = frame(&handle);
    press(&mut ui, Modifiers::NONE, Key::Tab);
    press(&mut ui, Modifiers::SHIFT, Key::A);
    execute(
        &handle,
        "audio import",
        &[long_fixture(&dir).to_str().unwrap(), "--track", "t2"],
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
fn files_drop_end_to_end_on_an_audio_lane_or_on_new_tracks() {
    for on_audio in [false, true] {
        let (dir, handle) = saved_session();
        if on_audio {
            execute(&handle, "track add", &["--audio"]);
        }
        let depth = handle.status().undo_depth;
        let mut ui = frame(&handle);
        let row = ui.get_by_label_contains("t1 t1").rect();
        let cursor = ui
            .output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Rect(shape)
                    if shape.stroke.color == Palette::default().visuals().text_color() =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("bar cursor");
        let first = fixture();
        let second = long_fixture(&dir);
        ui.input_mut().events.push(Event::PointerMoved(pos2(
            cursor.center().x + 2.0 * cursor.width(),
            row.center().y + row.height(),
        )));
        ui.input_mut()
            .dropped_files
            .extend([first, second].map(|path| -> DroppedFileHandle { Arc::new(FileDrop(path)) }));
        ui.step();

        let project = handle.snapshot();
        let (first_track, first) = project.clip("c1").unwrap();
        let (second_track, second) = project.clip("c2").unwrap();
        assert_eq!(first_track.id(), "t2");
        assert_eq!(second_track.id(), if on_audio { "t2" } else { "t3" });
        assert_eq!(first.start(), Ticks::try_from(8.0).unwrap());
        assert_eq!(second.start(), first.end());
        assert_eq!(handle.status().undo_depth, depth + 1);
        execute(&handle, "undo", &[]);
        assert!(handle.snapshot().clip("c1").is_err());
        assert!(handle.snapshot().clip("c2").is_err());
    }
}

#[test]
fn left_edge_drags_preview_then_trim_and_wheel_changes_gain_per_notch() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[long_fixture(&dir).to_str().unwrap()],
    );
    let mut ui = frame(&handle);
    let clip = audio_rect(&ui);
    let from = pos2(clip.left() + 2.0, clip.center().y);
    let to = from + vec2(clip.width() / 2.0, 0.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let depth = handle.status().undo_depth;
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(to),
    ] {
        ui.event(event);
        ui.step();
    }
    assert_audio_span(&handle, 0.0, 8.0, 0.0);
    assert!(ui.output().shapes.iter().any(|clipped| matches!(&clipped.shape,
        Shape::Rect(shape) if (shape.rect.left() - clip.center().x).abs() < 0.5 && (shape.rect.right() - clip.right()).abs() < 0.5
    )), "trimming previews the shortened span");
    ui.event(button(to, false));
    ui.step();
    assert_audio_span(&handle, 4.0, 4.0, 2.0);
    assert_eq!(handle.status().undo_depth, depth + 1);

    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        modifiers: Modifiers::CTRL,
        source: MouseWheelSource::Unknown,
        phase: egui::TouchPhase::Move,
    };
    ui.input_mut().events.extend([wheel.clone(), wheel]);
    ui.step();
    let project = handle.snapshot();
    assert_eq!(
        project
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .gain_db()
            .to_bits(),
        2.0_f64.to_bits()
    );
    assert_eq!(handle.status().undo_depth, depth + 3);
    execute(&handle, "undo", &[]);
    let project = handle.snapshot();
    assert_eq!(
        project
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .gain_db()
            .to_bits(),
        1.0_f64.to_bits()
    );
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
