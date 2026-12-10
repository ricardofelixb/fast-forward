//! Pixel drawing and views for the Komplete Kontrol display.

use crate::font;

const WIDTH: usize = 128;
const HEIGHT: usize = 32;
const GLYPH_WIDTH: usize = 3;
const GLYPH_HEIGHT: usize = 5;
const ADVANCE: usize = GLYPH_WIDTH + 1;

/// A 128×32 monochrome frame. The default frame is dark.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Frame {
    rows: [u128; HEIGHT],
}

impl Frame {
    /// Set a pixel, ignoring coordinates outside the screen.
    pub fn set(&mut self, x: usize, y: usize, on: bool) {
        if x < WIDTH && y < HEIGHT {
            let mask = 1_u128 << x;
            if on {
                self.rows[y] |= mask;
            } else {
                self.rows[y] &= !mask;
            }
        }
    }

    /// Read a pixel. Coordinates outside the screen are dark.
    pub fn get(&self, x: usize, y: usize) -> bool {
        x < WIDTH && y < HEIGHT && self.rows[y] & (1_u128 << x) != 0
    }

    /// Fill a rectangle, clipping it to the screen.
    pub fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, on: bool) {
        for row in y..y.saturating_add(h).min(HEIGHT) {
            for col in x..x.saturating_add(w).min(WIDTH) {
                self.set(col, row, on);
            }
        }
    }

    /// Light the pixels of text, substituting `?` for unsupported characters.
    /// A scale of zero draws nothing.
    pub fn text(&mut self, x: usize, y: usize, text: &str, scale: u8) {
        self.draw_text(x, y, text.chars(), usize::from(scale));
    }

    fn draw_text(&mut self, x: usize, y: usize, text: impl Iterator<Item = char>, scale: usize) {
        if scale == 0 || y >= HEIGHT {
            return;
        }
        for (left, character) in (x..WIDTH).step_by(ADVANCE * scale).zip(text) {
            let glyph = font::glyph(character);
            for row in 0..GLYPH_HEIGHT {
                for col in 0..GLYPH_WIDTH {
                    let bit = GLYPH_WIDTH * (GLYPH_HEIGHT - row) - col - 1;
                    if glyph & (1 << bit) != 0 {
                        self.fill(left + col * scale, y + row * scale, scale, scale, true);
                    }
                }
            }
        }
    }

    /// Return 32 newline-terminated rows of 128 `#` or `.` characters.
    pub fn to_ascii(&self) -> String {
        let mut ascii = String::with_capacity((WIDTH + 1) * HEIGHT);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                ascii.push(if self.get(x, y) { '#' } else { '.' });
            }
            ascii.push('\n');
        }
        ascii
    }
}
