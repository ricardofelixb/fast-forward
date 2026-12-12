//! Track paint follows the current positional ID and the live theme.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not open the piano roll")]
mod roll;

use egui::{Color32, Key, Rect, Shape, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_ui::{App, Palette};
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn fills(ui: &Window) -> impl Iterator<Item = (Rect, Color32)> + '_ {
    ui.output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) if !rect.fill.is_additive() && rect.stroke.is_empty() => {
                Some((rect.rect, rect.fill))
            }
            _ => None,
        })
}

fn assert_track(ui: &Window, id: &str, colour: Color32, stripe_colour: Color32) {
    let row = ui.get_by_label_contains(&format!("{id} ")).rect();
    let stripe = Rect::from_min_max(
        pos2(row.left(), row.top() + 1.0),
        pos2(row.left() + 3.0, row.bottom() - 1.0),
    );
    assert_eq!(
        fills(ui).find(|(rect, _)| *rect == stripe),
        Some((stripe, stripe_colour)),
        "header for {id}"
    );
    let timeline_left = row.right();
    assert_eq!(
        fills(ui)
            .filter(|(rect, fill)| *fill == colour
                && rect.left() >= timeline_left
                && row.y_range().contains(rect.center().y))
            .count(),
        1,
        "first pass for {id}"
    );
}

#[test]
fn track_colours_follow_ids_when_tracks_are_removed_or_inaudible() {
    let handle = session();
    for name in ["Lead", "Bass"] {
        execute(&handle, "track add", &[name]);
    }
    for id in ["t1", "t2", "t3"] {
        execute(&handle, "clip add", &[id, "4", "4"]);
    }
    let mut ui = frame(&handle);
    let palette = Palette::default();
    for id in ["t1", "t2", "t3"] {
        let colour = palette.track_colour(id);
        assert_track(&ui, id, colour, colour);
    }

    execute(&handle, "track remove", &["t2"]);
    ui.step();
    assert!(ui.query_by_label_contains("Lead").is_none());
    ui.get_by_label_contains("t2 Bass");
    let colour = palette.track_colour("t2");
    assert_track(&ui, "t2", colour, colour);

    execute(&handle, "track solo", &["t1"]);
    ui.step();
    assert_track(&ui, "t2", colour, palette.mix(colour, 0.4));
}

#[test]
fn loop_passes_and_labels_follow_the_updated_theme_next_frame() {
    let handle = session();
    execute(&handle, "clip add", &["t1", "4", "8"]);
    execute(&handle, "clip loop", &["c1", "3"]);
    let mut ui = frame(&handle);
    let next = Palette::parse(
        "mode = 'light'\nblue = '#314159'\nforeground = '#242424'\nbackground = '#fafafa'",
    );
    let check = |ui: &Window, palette: &Palette| {
        let colour = palette.track_colour("t1");
        assert_track(ui, "t1", colour, colour);
        assert_eq!(
            fills(ui)
                .filter(|(_, fill)| *fill == palette.mix(colour, 0.55))
                .count(),
            2,
            "loop repeats"
        );
        assert!(ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Text(text)
                if text.galley.text() == "c1 ×3" && text.fallback_color == palette.on(colour))
        }));
    };
    check(&ui, &Palette::default());
    let ctx = ui.ctx.clone();
    ui.state_mut()
        .as_mut()
        .unwrap()
        .set_palette(&ctx, next.clone());
    ui.step();
    check(&ui, &next);
}

#[test]
fn only_track_mixer_strips_have_a_colour_line() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "return add", &["Verb", "--effect", "reverb"]);
    let mut ui = frame(&handle);
    ui.key_press(Key::X);
    ui.step();

    let palette = Palette::default();
    let top = ui.get_by_label("t2").rect().top();
    let lines: Vec<_> = fills(&ui)
        .filter(|(rect, _)| {
            rect.top().to_bits() == top.to_bits() && rect.height().to_bits() == 2.0_f32.to_bits()
        })
        .collect();
    let [(lead, lead_colour), (bass, bass_colour)] = lines.as_slice() else {
        panic!("expected only two track strip lines, got {lines:?}");
    };
    assert_eq!(*lead_colour, palette.track_colour("t1"));
    assert_eq!(*bass_colour, palette.track_colour("t2"));
    assert_eq!(*bass, lead.translate(vec2(lead.width(), 0.0)));
    assert!(bass.contains(pos2(ui.get_by_label("Bass").rect().center().x, top)));
    assert!(bass.right() < ui.get_by_label("Verb").rect().center().x);
    assert!(bass.right() < ui.get_by_label("Output").rect().center().x);
}
