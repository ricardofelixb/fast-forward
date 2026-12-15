//! Clip frames and previews through a device-free arrangement.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests leave the piano roll closed")]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, Shape,
    StrokeKind,
    epaint::{RectShape, TextShape},
    pos2, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Command;
use ff_engine::Request;
use ff_ui::{App, Palette};
use roll::{execute, frame, frame_at_scale, session};

type Window = Harness<'static, Option<App>>;

fn fills(ui: &Window, fill: Color32) -> impl Iterator<Item = Rect> + '_ {
    let timeline_left = ui.get_by_label_contains("Master  ").rect().right();
    ui.output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == fill
                    && rect.stroke.is_empty()
                    && rect.rect.left() >= timeline_left
                    && rect.rect.width() > 3.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
}

fn lines(ui: &Window, ink: Color32) -> Vec<([Pos2; 2], f32)> {
    ui.output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::LineSegment {
                points: [a, b],
                stroke,
            } if stroke.color == ink && a.y.to_bits() == b.y.to_bits() => {
                Some(([*a, *b], stroke.width))
            }
            _ => None,
        })
        .collect()
}

fn title(ui: &Window, strip: Rect) -> Option<&TextShape> {
    ui.output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(text) if strip.contains(text.pos + text.galley.size() / 2.0) => Some(text),
            _ => None,
        })
}

fn outlines(ui: &Window, colour: Color32) -> impl Iterator<Item = &RectShape> {
    ui.output()
        .shapes
        .iter()
        .filter_map(move |clipped| match &clipped.shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT && rect.stroke.color == colour =>
            {
                Some(rect)
            }
            _ => None,
        })
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.01, "{actual} != {expected}");
}

fn wheel(ui: &mut Window, unit: MouseWheelUnit, delta: f32, modifiers: Modifiers) {
    ui.event(Event::MouseWheel {
        unit,
        delta: vec2(0.0, delta),
        modifiers,
        source: MouseWheelSource::Unknown,
        phase: egui::TouchPhase::Move,
    });
    ui.step();
}

#[test]
fn paints_a_padded_title_and_three_notes_in_each_pass() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "4", "16"]);
    for (pitch, start) in [("C3", "5"), ("C4", "8"), ("C5", "12")] {
        execute(&handle, "note add", &["t1", pitch, start, "1"]);
    }
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let ink = palette.track_colour("t1");
    let strip = fills(&ui, ink).next().expect("first title strip");
    let label = title(&ui, strip).expect("clip title");
    close(label.pos.x, strip.left() + 4.0);
    close(label.pos.y + label.galley.size().y / 2.0, strip.center().y);
    assert_eq!(label.fallback_color, palette.on(ink));
    let strip_height = strip.height();
    ui.key_press_modifiers(Modifiers::CTRL, Key::Minus);
    ui.step();

    for loops in [1, 4] {
        if loops > 1 {
            execute(&handle, "clip loop", &["c1", "4"]);
            ui.step();
        }
        for (colour, fill, count) in [(ink, 0.28, 1), (palette.mix(ink, 0.55), 0.16, loops - 1)] {
            let strips: Vec<_> = fills(&ui, colour).collect();
            let bodies: Vec<_> = fills(&ui, palette.mix(ink, fill)).collect();
            assert_eq!(strips.len(), count);
            assert_eq!(bodies.len(), count);
            let notes = lines(&ui, colour);
            assert_eq!(notes.len(), 3 * count);
            for ((strip, body), notes) in
                strips.into_iter().zip(bodies).zip(notes.as_chunks::<3>().0)
            {
                close(strip.bottom(), body.top());
                close(strip.height(), strip_height);
                for (([a, b], width), (beat, y)) in notes.iter().zip([
                    (1.0, body.bottom() - 2.0),
                    (4.0, body.center().y),
                    (8.0, body.top() + 2.0),
                ]) {
                    let cell = body.width() / 16.0;
                    close(a.x, body.left() + beat * cell);
                    close(b.x - a.x, cell);
                    close(a.y, y);
                    close(*width, (body.height() / 24.0).clamp(1.0, 3.0));
                    assert!(body.contains(*a) && body.contains(*b));
                }
            }
        }
    }
}

#[test]
fn paints_the_clip_title_at_fractional_display_scale() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "4", "16"]);
    let ink = Palette::default().track_colour("t1");
    for scale in [1.6667, 1.75] {
        let ui = frame_at_scale(&handle, scale, |app| app);
        let strip = fills(&ui, ink).next().expect("clip title strip");
        let label = title(&ui, strip).unwrap_or_else(|| panic!("missing clip title at {scale}×"));
        assert_eq!(label.galley.text(), "c1");
        close(label.pos.y + label.galley.size().y / 2.0, strip.center().y);
    }
}

#[test]
fn a_single_pitch_is_centred_and_notes_are_clipped_to_the_visible_pass() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "4", "4"]);
    execute(&handle, "clip loop", &["c1", "2"]);
    execute(&handle, "note add", &["t1", "C4", "5", "0.03125"]);
    execute(&handle, "note add", &["t1", "C4", "6", "4"]);
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let ink = palette.track_colour("t1");
    let body = |ui: &Window| {
        fills(ui, palette.mix(ink, 0.28))
            .next()
            .expect("first clip body")
    };
    let first = body(&ui);
    let notes = lines(&ui, ink);
    let [([tiny_start, tiny_end], _), ([long_start, long_end], _)] = notes.as_slice() else {
        panic!("expected two horizontal note lines, got {notes:?}");
    };
    close(tiny_end.x - tiny_start.x, 1.0);
    close(long_start.y, first.center().y);
    close(long_end.x, first.right());

    let cell = first.width() / 4.0;
    ui.hover_at(first.center());
    wheel(
        &mut ui,
        MouseWheelUnit::Point,
        -4.5 * cell,
        Modifiers::SHIFT,
    );
    let clipped = body(&ui);
    let notes = lines(&ui, ink);
    assert_eq!(notes.len(), 2);
    close(notes[0].0[0].x, clipped.left() + cell / 2.0);
    close(notes[1].0[1].x, clipped.right());

    wheel(
        &mut ui,
        MouseWheelUnit::Point,
        -2.0 * cell,
        Modifiers::SHIFT,
    );
    let clipped = body(&ui);
    let notes = lines(&ui, ink);
    assert_eq!(notes.len(), 1);
    close(notes[0].0[0].x, clipped.left());
    close(notes[0].0[1].x, clipped.right());
}

#[test]
fn a_pass_zoomed_below_eight_pixels_draws_no_notes() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "2"]);
    execute(&handle, "note add", &["t1", "C4", "0", "1"]);
    let mut ui = frame(&handle);
    let ink = Palette::default().track_colour("t1");
    assert_eq!(lines(&ui, ink).len(), 1);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Minus);
    ui.step();
    assert!(fills(&ui, ink).next().expect("title strip").width() < 8.0);
    assert_eq!(lines(&ui, ink), []);
}

#[test]
fn only_the_first_512_notes_are_drawn() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "16"]);
    let commands = (0..513).rev().enumerate().map(|(index, note)| {
        let start = (f64::from(note) / 64.0).to_string();
        let command = Command::parse_text("note add", &["t1", "C4", &start, "0.03125"])
            .expect("valid preview note");
        (index + 1, command)
    });
    handle
        .execute(Request::Batch(commands.collect()))
        .result
        .unwrap();
    let ui = frame(&handle);
    let ink = Palette::default().track_colour("t1");
    let strip = fills(&ui, ink).next().expect("title strip");
    let notes = lines(&ui, ink);
    assert_eq!(notes.len(), 512);
    close(notes[0].0[0].x, strip.left());
    assert!(notes[511].0[0].x < strip.center().x);
}

#[test]
fn a_title_uses_an_ellipsis_or_disappears_if_fewer_than_three_characters_fit() {
    let handle = session();
    for index in 0..9 {
        execute(
            &handle,
            "clip add",
            &["t1", &(4000 + index * 4).to_string(), "4"],
        );
    }
    execute(&handle, "clip add", &["t1", "0", "4"]);
    execute(&handle, "clip loop", &["c10", "12"]);
    let ink = Palette::default().track_colour("t1");
    let strip = |ui: &Window| fills(ui, ink).next().expect("title strip");
    let mut ui = frame(&handle);
    let first = strip(&ui);
    ui.key_press_modifiers(Modifiers::CTRL, Key::Minus);
    ui.step();
    close(strip(&ui).width(), first.width() / 2.0);
    assert!(title(&ui, strip(&ui)).is_none());

    let mut ui = frame(&handle);
    ui.hover_at(pos2(first.left(), first.top() - 4.0));
    wheel(&mut ui, MouseWheelUnit::Line, 2.0, Modifiers::CTRL);
    let strip = strip(&ui);
    let label = title(&ui, strip).expect("shortened title");
    assert_eq!(label.galley.rows[0].text(), "c10…");
    assert!(label.pos.x + label.galley.size().x <= strip.right() - 4.0);
}

#[test]
fn selected_and_hover_outlines_keep_the_bar_cursor_first() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "0", "8"]);
    let mut ui = frame(&handle);
    let palette = Palette::default();
    let ink = palette.track_colour("t1");
    let strip = fills(&ui, ink).next().expect("title strip");
    let body = fills(&ui, palette.mix(ink, 0.28))
        .next()
        .expect("clip body");
    let clip = strip.union(body);
    let foreground = palette.visuals().text_color();
    let selected: Vec<_> = outlines(&ui, foreground).collect();
    assert_eq!(selected.len(), 2);
    close(selected[0].rect.width(), clip.width() / 2.0);
    close(selected[0].stroke.width, 1.0);
    assert_eq!(selected[1].rect, clip);
    close(selected[1].stroke.width, 2.0);
    assert_eq!(selected[1].stroke_kind, StrokeKind::Outside);

    let hover = palette.visuals().weak_text_color();
    assert_eq!(outlines(&ui, hover).count(), 0);
    ui.hover_at(body.center());
    ui.step();
    let hovered: Vec<_> = outlines(&ui, hover).collect();
    assert_eq!(hovered.len(), 1);
    assert_eq!(hovered[0].rect, clip);
    close(hovered[0].stroke.width, 1.0);
    assert_eq!(hovered[0].stroke_kind, StrokeKind::Inside);

    ui.hover_at(body.right_center() + vec2(4.0, 0.0));
    ui.step();
    assert_eq!(outlines(&ui, hover).count(), 0);
}
