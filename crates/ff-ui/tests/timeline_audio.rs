//! Audio timeline gestures and painting through a device-free window.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(
    dead_code,
    reason = "only the session command and frame helpers are needed"
)]
mod roll;

use std::{fs, path::PathBuf};

use egui::{Rect, Shape};
use egui_kittest::Harness;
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

#[test]
fn paints_cached_waveform_and_replaces_it_with_a_missing_label() {
    let (dir, handle) = saved_session();
    execute(
        &handle,
        "audio import",
        &[fixture().to_str().unwrap(), "--length", "1"],
    );
    let mut ui = frame(&handle);
    let rect = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if shape.fill == Palette::default().accent().gamma_multiply(0.2) => {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("low-alpha audio clip");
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
