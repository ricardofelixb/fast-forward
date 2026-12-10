//! Komplete Kontrol HID control reports.

use crate::models::Model;

const INPUT_ID: u8 = 0x01;
const FLAGS_END: usize = 6;
const KNOBS_END: usize = 22;
const TOUCH_BIT: u32 = 25;
const BUTTON_MASK: u64 = ((1 << TOUCH_BIT) - 1) | Button::Press.mask();
const DIAL_MASK: u8 = 0x0f;

/// A button on the keyboard or a push of the 4-D encoder.
// Discriminants are the HID flag bits in PROTOCOL.md, not ordinal indices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Button {
    /// Shift modifier.
    Shift = 0,
    /// Scale mode.
    Scale = 1,
    /// Arpeggiator.
    Arp = 2,
    /// Undo.
    Undo = 3,
    /// Quantize.
    Quantize = 4,
    /// Ideas.
    Ideas = 5,
    /// Loop.
    Loop = 6,
    /// Metronome.
    Metro = 7,
    /// Tempo.
    Tempo = 8,
    /// Play.
    Play = 9,
    /// Record.
    Rec = 10,
    /// Stop.
    Stop = 11,
    /// Previous preset.
    PresetUp = 12,
    /// Next preset.
    PresetDown = 13,
    /// Previous knob page.
    PageLeft = 14,
    /// Next knob page.
    PageRight = 15,
    /// Browser.
    Browser = 16,
    /// Plug-in.
    Plugin = 17,
    /// Track.
    Track = 18,
    /// Lower the keyboard octave.
    OctaveDown = 19,
    /// Raise the keyboard octave.
    OctaveUp = 20,
    /// Push the 4-D encoder up.
    Up = 21,
    /// Push the 4-D encoder left.
    Left = 22,
    /// Push the 4-D encoder right.
    Right = 23,
    /// Push the 4-D encoder down.
    Down = 24,
    /// Press the 4-D encoder.
    Press = 33,
}

impl Button {
    const fn mask(self) -> u64 {
        1 << (self as u8)
    }
}

/// The decoded absolute state of the keyboard controls.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Controls {
    buttons: u64,
    knobs: [u16; 8],
    touched: u8,
    encoder: u8,
}

impl Controls {
    /// Set whether a button is pressed.
    pub const fn set_button(&mut self, button: Button, pressed: bool) {
        let mask = button.mask();
        self.buttons = if pressed {
            self.buttons | mask
        } else {
            self.buttons & !mask
        };
    }

    /// Set the absolute position of a knob at a zero-based index.
    ///
    /// # Panics
    /// Panics if the index is not in `0..8`.
    pub const fn set_knob(&mut self, knob: u8, position: u16) {
        self.knobs[knob as usize] = position;
    }

    /// Set whether a knob at a zero-based index is touched.
    ///
    /// # Panics
    /// Panics if the index is not in `0..8`.
    pub const fn set_touched(&mut self, knob: u8, on: bool) {
        assert!(knob < 8, "knob index out of range");
        let mask = 1 << knob;
        self.touched = if on {
            self.touched | mask
        } else {
            self.touched & !mask
        };
    }

    /// Set the absolute 4-D dial position, taken modulo 16.
    pub const fn set_encoder(&mut self, position: u8) {
        self.encoder = position & DIAL_MASK;
    }
}

/// A report cannot be read as a control report for this model.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ReportError {
    /// The report has the wrong length for the model.
    #[error("expected {expected} input bytes, got {actual}")]
    Length {
        /// Required report length, including the ID.
        expected: usize,
        /// Received report length.
        actual: usize,
    },
    /// The report ID is not the control report ID.
    #[error("expected input report ID 0x01, got {actual:#04x}")]
    Id {
        /// Received report ID.
        actual: u8,
    },
}

struct Layout {
    length: usize,
    encoder_offset: usize,
}

const fn layout(model: Model) -> Layout {
    match model {
        Model::M32 => Layout {
            length: 38,
            encoder_offset: 24,
        },
        Model::A25 | Model::A49 | Model::A61 => Layout {
            length: 30,
            encoder_offset: 28,
        },
    }
}

/// Read the control fields, ignoring undocumented bits and padding.
///
/// # Errors
/// Returns an error if the report length or ID is wrong.
pub fn parse(model: Model, report: &[u8]) -> Result<Controls, ReportError> {
    let layout = layout(model);
    if report.len() != layout.length {
        return Err(ReportError::Length {
            expected: layout.length,
            actual: report.len(),
        });
    }
    if report[0] != INPUT_ID {
        return Err(ReportError::Id { actual: report[0] });
    }

    let mut flags = [0; 8];
    flags[..FLAGS_END - 1].copy_from_slice(&report[1..FLAGS_END]);
    let flags = u64::from_le_bytes(flags);
    let knobs = std::array::from_fn(|knob| {
        let offset = FLAGS_END + 2 * knob;
        u16::from_le_bytes([report[offset], report[offset + 1]])
    });
    Ok(Controls {
        buttons: flags & BUTTON_MASK,
        knobs,
        touched: (flags >> TOUCH_BIT).to_le_bytes()[0],
        encoder: report[layout.encoder_offset] & DIAL_MASK,
    })
}

/// Write a synthetic input report with the given controls and zero padding.
pub fn encode(model: Model, controls: &Controls) -> Vec<u8> {
    let layout = layout(model);
    let mut report = vec![0; layout.length];
    report[0] = INPUT_ID;
    let flags = controls.buttons | (u64::from(controls.touched) << TOUCH_BIT);
    report[1..FLAGS_END].copy_from_slice(&flags.to_le_bytes()[..FLAGS_END - 1]);
    for (field, position) in report[FLAGS_END..KNOBS_END]
        .chunks_exact_mut(2)
        .zip(controls.knobs)
    {
        field.copy_from_slice(&position.to_le_bytes());
    }
    report[layout.encoder_offset] = controls.encoder;
    report
}
