//! Pixel layout and report tests for the controller display.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use ff_kontrol::screen::Frame;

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
