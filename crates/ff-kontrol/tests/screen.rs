//! Pixel layout and report tests for the controller display.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use ff_kontrol::models::Model;
use ff_kontrol::screen::{Frame, KnobLabel, detail, message, page, reports};

#[test]
fn frame_starts_dark_and_clips_at_the_edges() {
    let mut frame = Frame::default();
    assert_eq!(frame.to_ascii(), (".".repeat(128) + "\n").repeat(32));

    frame.fill(126, 30, usize::MAX, usize::MAX, true);
    frame.set(127, 31, false);
    frame.set(128, 0, true);
    frame.set(0, 32, true);
    for y in 0..32 {
        for x in 0..128 {
            assert_eq!(frame.get(x, y), x >= 126 && y >= 30 && (x, y) != (127, 31));
        }
    }
    assert!(!frame.get(128, 0));
    assert!(!frame.get(0, 32));
    frame.fill(126, 30, 2, 2, false);
    assert_eq!(frame.to_ascii(), Frame::default().to_ascii());
}

#[test]
fn printable_glyphs_are_distinct_and_fit_in_their_cells() {
    let mut seen = BTreeSet::new();
    for glyph in ' '..='~' {
        let mut frame = Frame::default();
        frame.text(0, 0, &glyph.to_string(), 1);
        let pixels = frame.to_ascii();
        assert!(seen.insert(pixels.clone()), "duplicate glyph for {glyph:?}");
        assert_eq!(pixels.contains('#'), glyph != ' ');
        for (y, row) in pixels.lines().enumerate() {
            for (x, pixel) in row.bytes().enumerate() {
                assert!(pixel != b'#' || (x < 3 && y < 5), "{glyph:?} at {x},{y}");
            }
        }
    }
}

#[test]
fn text_uses_one_cell_per_character_and_doubles_each_pixel_at_scale_two() {
    let mut normal = Frame::default();
    normal.text(0, 0, "AéΩ", 1);
    let mut expected = Frame::default();
    expected.text(0, 0, "A", 1);
    expected.text(4, 0, "?", 1);
    expected.text(8, 0, "?", 1);
    assert_eq!(normal.to_ascii(), expected.to_ascii());

    let mut doubled = Frame::default();
    doubled.text(0, 0, "AéΩ", 2);
    for y in 0..32 {
        for x in 0..128 {
            assert_eq!(doubled.get(x, y), normal.get(x / 2, y / 2));
        }
    }

    let mut clipped = Frame::default();
    clipped.text(127, 31, "A", 2);
    assert!(clipped.get(127, 31));
    let mut blank = Frame::default();
    blank.text(0, 0, "A", 0);
    assert_eq!(blank.to_ascii(), Frame::default().to_ascii());
}

fn labels(entries: &[(usize, &str, &str, Option<f32>)]) -> [Option<KnobLabel>; 8] {
    let mut labels = [const { None }; 8];
    for &(slot, name, value, fraction) in entries {
        labels[slot] = Some(KnobLabel {
            name: name.into(),
            value: value.into(),
            fraction,
        });
    }
    labels
}

fn assert_frame(frame: &Frame, expected: &str) {
    let actual = frame.to_ascii();
    assert!(actual == expected, "actual frame:\n{actual}");
}

#[test]
fn full_page_shows_all_eight_knobs() {
    let knobs = labels(&[
        (0, "Cutoff", "1.2 kHz", Some(0.25)),
        (1, "Reso", "40%", Some(0.4)),
        (2, "Drive", "+3 dB", Some(0.5)),
        (3, "Mix", "75%", Some(0.75)),
        (4, "Attack", "8 ms", Some(0.125)),
        (5, "Decay", "24 ms", Some(0.375)),
        (6, "Sustain", "60%", Some(0.6)),
        (7, "Release", "200 ms", Some(1.0)),
    ]);
    assert_frame(
        &page("Filter", 2, 3, &knobs),
        include_str!("fixtures/screen/full-page.txt"),
    );
}

#[test]
fn sparse_page_leaves_slots_empty_and_keeps_the_page_number_visible() {
    let knobs = labels(&[(0, "Vol", "-6 dB", None), (6, "Pan", "L50", Some(0.25))]);
    assert_frame(
        &page(
            "An unusually long track name that won't fit",
            12,
            16,
            &knobs,
        ),
        include_str!("fixtures/screen/sparse-page.txt"),
    );
}

#[test]
fn page_clips_knob_text_without_spilling_into_the_next_slot() {
    let knobs = labels(&[
        (0, "SuperLongName", "123456789abcdef", None),
        (1, "Pitch", "C4", None),
    ]);
    assert_frame(
        &page("Synth", 1, 1, &knobs),
        include_str!("fixtures/screen/clipped-name.txt"),
    );
}

#[test]
fn detail_shows_a_double_size_value_and_full_width_bar() {
    assert_frame(
        &detail("Filter cutoff", "1200 Hz", Some(0.625)),
        include_str!("fixtures/screen/detail.txt"),
    );
    let blank = Frame::default();
    for fraction in [None, Some(-1.0), Some(0.0), Some(f32::NAN)] {
        assert_eq!(detail("", "", fraction), blank);
    }
    let full = detail("", "", Some(2.0));
    assert_eq!(full, detail("", "", Some(1.0)));
    assert!((0..128).all(|x| full.get(x, 31)));
}

#[test]
fn message_centers_three_lines_and_stops_at_five() {
    assert_frame(
        &message(&["Fast Forward", "Kontrol ready", "Turn a knob"]),
        include_str!("fixtures/screen/message.txt"),
    );
    assert_eq!(message(&[]), Frame::default());
    assert_eq!(
        message(&["One", "Two", "Three", "Four", "Five", "Six"]),
        message(&["One", "Two", "Three", "Four", "Five"]),
    );
}

fn probe_frame() -> Frame {
    let mut frame = Frame::default();
    frame.fill(0, 0, 8, 8, true);
    frame.fill(0, 0, 128, 1, true);
    frame.fill(0, 31, 128, 1, true);
    frame.fill(0, 0, 1, 32, true);
    frame.fill(127, 0, 1, 32, true);
    frame
}

#[test]
fn m32_reports_match_the_probe_generated_fixture() {
    let expected: Vec<Vec<u8>> = include_str!("fixtures/screen/m32-probe.hex")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            line.split_ascii_whitespace()
                .map(|hex| u8::from_str_radix(hex, 16).unwrap())
                .collect()
        })
        .collect();
    assert_eq!(reports(Model::M32, &probe_frame()), expected);
}

#[test]
fn a_series_reports_match_the_documented_layout() {
    // Each payload is two 128-byte pages. The top horizontal line clears bit 0,
    // the bottom horizontal line clears bit 7, and the vertical lines clear all bits.
    let mut top = vec![0xff; 265];
    top[..9].copy_from_slice(&[0xe0, 0, 0, 0, 0, 0x80, 0, 2, 0]);
    top[9..17].fill(0);
    top[17..136].fill(0xfe);
    top[136..138].fill(0);
    top[264] = 0;

    let mut bottom = vec![0xff; 265];
    bottom[..9].copy_from_slice(&[0xe0, 0, 0, 2, 0, 0x80, 0, 2, 0]);
    bottom[9] = 0;
    bottom[136..138].fill(0);
    bottom[138..264].fill(0x7f);
    bottom[264] = 0;

    let frame = probe_frame();
    let expected = [top, bottom];
    for model in [Model::A25, Model::A49, Model::A61] {
        assert_eq!(reports(model, &frame), expected, "{}", model.name());
    }
}
