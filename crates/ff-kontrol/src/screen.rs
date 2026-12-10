//! Pixel drawing and views for the Komplete Kontrol display.

use crate::{font, models::Model};

const WIDTH: usize = 128;
const HEIGHT: usize = 32;
const GLYPH_WIDTH: usize = 3;
const GLYPH_HEIGHT: usize = 5;
const ADVANCE: usize = GLYPH_WIDTH + 1;
const LINE_HEIGHT: usize = GLYPH_HEIGHT + 1;
const KNOBS_PER_ROW: usize = 4;
const KNOB_WIDTH: usize = WIDTH / KNOBS_PER_ROW;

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

/// The text and optional value bar for one knob on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct KnobLabel {
    /// Parameter name.
    pub name: String,
    /// Formatted parameter value, including any units.
    pub value: String,
    /// Normalized bar length. Values outside 0–1 are clipped.
    pub fraction: Option<f32>,
}

/// Draw a title and page number above two rows of four knob labels.
pub fn page(title: &str, page: usize, pages: usize, knobs: &[Option<KnobLabel>; 8]) -> Frame {
    let mut frame = Frame::default();
    let counter = format!("{page}/{pages}");
    let counter_x = WIDTH.saturating_sub(ADVANCE * counter.len());
    let title_cells = (counter_x / ADVANCE).saturating_sub(1);
    frame.draw_text(0, 0, title.chars().take(title_cells), 1);
    frame.text(counter_x, 0, &counter, 1);
    frame.fill(0, GLYPH_HEIGHT, WIDTH, 1, true);

    for (slot, label) in knobs.iter().enumerate() {
        if let Some(label) = label {
            let x = (slot % KNOBS_PER_ROW) * KNOB_WIDTH;
            let y = 7 + (slot / KNOBS_PER_ROW) * 13;
            let cells = KNOB_WIDTH / ADVANCE;
            frame.draw_text(x, y, label.name.chars().take(cells), 1);
            frame.draw_text(x, y + LINE_HEIGHT, label.value.chars().take(cells), 1);
            bar(
                &mut frame,
                x,
                y + LINE_HEIGHT + GLYPH_HEIGHT,
                KNOB_WIDTH,
                label.fraction,
            );
        }
    }
    frame
}

/// Draw a larger value and a screen-width bar for one knob.
pub fn detail(name: &str, value: &str, fraction: Option<f32>) -> Frame {
    let mut frame = Frame::default();
    frame.text(0, 0, name, 1);
    frame.text(0, 11, value, 2);
    bar(&mut frame, 0, HEIGHT - 1, WIDTH, fraction);
    frame
}

/// Draw up to five left-aligned lines, centered vertically as a group.
pub fn message(lines: &[&str]) -> Frame {
    let mut frame = Frame::default();
    let count = lines.len().min(5);
    let height = (count * LINE_HEIGHT).saturating_sub(1);
    let top = (HEIGHT - height) / 2;
    for (line, text) in lines.iter().take(count).enumerate() {
        frame.text(0, top + line * LINE_HEIGHT, text, 1);
    }
    frame
}

fn bar(frame: &mut Frame, x: usize, y: usize, width: usize, fraction: Option<f32>) {
    if let Some(fraction) = fraction {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the rounded width is in 0..=128 and NaN draws zero pixels"
        )]
        let pixels = (fraction.clamp(0.0, 1.0) * width as f32).round() as usize;
        frame.fill(x, y, pixels, 1, true);
    }
}

/// Encode a frame as two HID output reports in display order.
/// The documented polarity and pixel order await visual verification on hardware.
pub fn reports(model: Model, frame: &Frame) -> Vec<Vec<u8>> {
    // PROTOCOL.md uses the same candidate layout for M32 and A-series keyboards.
    match model {
        Model::M32 | Model::A25 | Model::A49 | Model::A61 => [0, 2]
            .into_iter()
            .map(|page| screen_report(page, frame))
            .collect(),
    }
}

fn screen_report(page: u8, frame: &Frame) -> Vec<u8> {
    const PAGE_HEIGHT: usize = 8;
    const PAGES_PER_REPORT: usize = 2;
    let header = [0xe0, 0, 0, page, 0, 0x80, 0, 2, 0];
    let mut output = Vec::with_capacity(header.len() + PAGES_PER_REPORT * WIDTH);
    output.extend(header);

    let start = usize::from(page);
    for page in start..start + PAGES_PER_REPORT {
        for x in 0..WIDTH {
            let mut column = 0xff;
            for bit in 0..PAGE_HEIGHT {
                if frame.get(x, page * PAGE_HEIGHT + bit) {
                    column &= !(1 << bit);
                }
            }
            output.push(column);
        }
    }
    output
}
