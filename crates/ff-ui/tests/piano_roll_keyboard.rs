//! The keyboard strip and note grid share rows without sharing hit targets.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
mod roll;

use egui::StrokeKind;
use egui::{
    Color32, Event, Modifiers, MouseWheelSource, MouseWheelUnit, Shape, TextStyle, TouchPhase, vec2,
};
use egui_kittest::kittest::Queryable;
use ff_ui::Palette;
use roll::{execute, focus_roll, frame, notes_painted, session};

#[test]
fn kit_labels_follow_chromatic_rows_and_unmapped_keys_still_accept_notes() {
    let handle = session();
    execute(&handle, "kit new", &["key-rack"]);
    execute(
        &handle,
        "kit pad set",
        &["key-rack", "C4", "init", "--label", "Kick"],
    );
    execute(&handle, "track patch", &["t1", "key-rack"]);
    execute(&handle, "note add", &["t1", "C4", "1", "1", "--vel", "127"]);
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let note = notes_painted(&ui).next().unwrap();
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "C4 Kick"
            && (text.pos.y + text.galley.rect.center().y - note.center().y).abs() < 1.0)
    }));

    ui.key_press(egui::Key::ArrowUp);
    ui.step();
    ui.key_press(egui::Key::Enter);
    ui.step();
    ui.get_by_label_contains("No pad at C#4");
    let after = handle.snapshot();
    assert!(
        after.tracks()[0]
            .notes()
            .iter()
            .any(|note| note.pitch().midi() == 61)
    );
    assert!(
        after.tracks()[0]
            .notes()
            .iter()
            .any(|note| note.pitch().midi() == 60)
    );
}

#[test]
fn keys_and_octave_labels_follow_the_grid_after_scrolling() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    for pitch in ["C4", "C#4"] {
        execute(
            &handle,
            "note add",
            &["t1", pitch, "1", "1", "--vel", "127"],
        );
    }
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let before = notes_painted(&ui).next().unwrap();
    ui.hover_at(before.center());
    ui.step();
    ui.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    ui.step();

    let mut notes = notes_painted(&ui);
    let c = notes.next().unwrap();
    let sharp = notes.next().unwrap();
    assert!((c.top() - before.bottom()).abs() < 0.01);
    let font = TextStyle::Monospace.resolve(&ui.ctx.global_style());
    let cell = ui.ctx.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let key = |top: f32, fill| {
        ui.output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Rect(key)
                    if key.fill == fill
                        && (key.rect.top() - top).abs() < 0.01
                        && key.rect.right() <= c.left() =>
                {
                    Some(key.rect)
                }
                _ => None,
            })
            .expect("a key starts on the note's row")
    };
    let white = key(c.top(), Color32::from_gray(0x1f));
    let black = key(sharp.top(), Color32::from_gray(0x0b));
    assert!((white.height() - c.height()).abs() < 0.01);
    assert!((black.height() - sharp.height()).abs() < 0.01);
    assert!((white.left() - black.left()).abs() < 0.01);
    assert!((white.width() - font.size * 3.4).abs() < 0.01);
    assert!((white.right() - black.right() - cell).abs() < 0.01);
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "C4"
            && white.contains(text.pos + text.galley.rect.center().to_vec2()))
    }));
    drop(notes);

    let before = handle.status();
    let point = white.center();
    ui.hover_at(point);
    ui.step();
    for _ in 0..2 {
        ui.drag_at(point);
        ui.step();
        ui.drop_at(point);
        ui.step();
    }
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(notes_painted(&ui).collect::<Vec<_>>(), [c, sharp]);
}

#[test]
fn hover_outlines_the_key_from_the_strip_or_grid_and_clears_on_leave() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(
        &handle,
        "note add",
        &["t1", "D#4", "1", "1", "--vel", "127"],
    );
    let mut ui = frame(&handle);
    focus_roll(&mut ui);
    let note = notes_painted(&ui).next().unwrap();
    let key = ui
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(key)
                if key.fill == Color32::from_gray(0x0b)
                    && (key.rect.top() - note.top()).abs() < 0.01
                    && key.rect.right() < note.left() =>
            {
                Some(key.rect)
            }
            _ => None,
        })
        .unwrap();
    let accented = |ui: &egui_kittest::Harness<'_, _>| {
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect) if rect.rect == key
                && rect.stroke_kind == StrokeKind::Inside
                && rect.stroke.color == Palette::default().accent()
                && rect.stroke.width > 0.0)
        })
    };
    for point in [key.center(), note.center()] {
        ui.hover_at(point);
        ui.step();
        assert!(accented(&ui));
    }
    ui.event(Event::PointerGone);
    ui.step();
    assert!(!accented(&ui));
}

#[test]
fn note_fills_mix_the_track_colour_without_changing_geometry() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "4"]);
    for (start, velocity) in [("0.5", "1"), ("1.5", "64"), ("2.5", "127")] {
        execute(
            &handle,
            "note add",
            &["t1", "C4", start, "0.5", "--vel", velocity],
        );
    }
    for theme in [
        include_str!("../../../tools/shot/dark.toml"),
        include_str!("../../../tools/shot/light.toml"),
    ] {
        let palette = Palette::parse(theme);
        let mut ui = frame(&handle);
        let ctx = ui.ctx.clone();
        ui.state_mut()
            .as_mut()
            .unwrap()
            .set_palette(&ctx, palette.clone());
        focus_roll(&mut ui);
        for (left, share) in [(40.0, 0.4), (120.0, 0.7), (200.0, 1.0)] {
            let fill = palette.mix(palette.track_colour("t1"), share);
            assert!(
                ui.output().shapes.iter().any(|clipped| {
                    matches!(&clipped.shape, Shape::Rect(note) if note.fill == fill
                    && note.stroke.width > 0.0
                    && (note.rect.width() - 40.0).abs() < 0.01
                    && (note.rect.left() - clipped.clip_rect.left() - left).abs() < 0.01)
                }),
                "missing note at {left} with fill {fill:?}"
            );
        }
    }
}
