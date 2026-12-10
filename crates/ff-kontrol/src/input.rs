//! Komplete Kontrol HID control reports.

use crate::models::Model;

const INPUT_ID: u8 = 0x01;
const FLAGS_END: usize = 6;
const KNOBS_END: usize = 22;
const TOUCH_BIT: u32 = 25;
const BUTTON_MASK: u64 = ((1 << TOUCH_BIT) - 1) | Button::Press.mask();
// M32 shares its dial byte with other bits. A-series uses values 0–15 at byte 28.
const DIAL_MASK: u8 = 0x0f;
const DIAL_RANGE: i32 = 16;
const KNOB_RANGE: i32 = 1000;
const COUNTS_PER_DETENT: i32 = 8;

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
    const ALL: [Self; 26] = [
        Self::Shift,
        Self::Scale,
        Self::Arp,
        Self::Undo,
        Self::Quantize,
        Self::Ideas,
        Self::Loop,
        Self::Metro,
        Self::Tempo,
        Self::Play,
        Self::Rec,
        Self::Stop,
        Self::PresetUp,
        Self::PresetDown,
        Self::PageLeft,
        Self::PageRight,
        Self::Browser,
        Self::Plugin,
        Self::Track,
        Self::OctaveDown,
        Self::OctaveUp,
        Self::Up,
        Self::Left,
        Self::Right,
        Self::Down,
        Self::Press,
    ];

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
    let (knob_fields, _) = report[FLAGS_END..KNOBS_END].as_chunks::<2>();
    let knobs = std::array::from_fn(|knob| u16::from_le_bytes(knob_fields[knob]));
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
    let (knob_fields, _) = report[FLAGS_END..KNOBS_END].as_chunks_mut::<2>();
    for (field, position) in knob_fields.iter_mut().zip(controls.knobs) {
        *field = position.to_le_bytes();
    }
    report[layout.encoder_offset] = controls.encoder;
    report
}

/// A control change since the previous valid report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// A button was pushed.
    Pressed(Button),
    /// A button was let go.
    Released(Button),
    /// One of the eight knobs turned by whole detents.
    Turned {
        /// Zero-based knob index.
        knob: u8,
        /// Signed detents, positive clockwise.
        steps: i32,
    },
    /// A knob touch began or ended.
    Touched {
        /// Zero-based knob index.
        knob: u8,
        /// Whether the knob is now touched.
        on: bool,
    },
    /// The 4-D dial turned.
    Encoder {
        /// Signed dial steps, positive clockwise.
        steps: i32,
    },
}

/// Turns a stream of absolute reports into relative control changes.
#[derive(Debug)]
pub struct Decoder {
    model: Model,
    previous: Option<Controls>,
    remainders: [i32; 8],
}

impl Decoder {
    /// Start without a baseline. The first valid report establishes it silently.
    pub const fn new(model: Model) -> Self {
        Self {
            model,
            previous: None,
            remainders: [0; 8],
        }
    }

    /// Append control changes to `out`. Invalid reports leave the baseline alone.
    pub fn feed(&mut self, report: &[u8], out: &mut Vec<Event>) {
        let Ok(current) = parse(self.model, report) else {
            return;
        };
        let Some(previous) = self.previous.replace(current) else {
            return;
        };

        button_edges(&previous, &current, out);
        self.knob_changes(&previous, &current, out);
        let steps = wrapped_delta(previous.encoder, current.encoder, DIAL_RANGE);
        if steps != 0 {
            out.push(Event::Encoder { steps });
        }
    }

    fn knob_changes(&mut self, previous: &Controls, current: &Controls, out: &mut Vec<Event>) {
        let touch_changes = previous.touched ^ current.touched;
        for knob in 0_u8..8 {
            let i = usize::from(knob);
            let delta = wrapped_delta(previous.knobs[i], current.knobs[i], KNOB_RANGE);
            let counts = self.remainders[i] + delta;
            let steps = counts / COUNTS_PER_DETENT;
            self.remainders[i] = counts % COUNTS_PER_DETENT;
            if steps != 0 {
                out.push(Event::Turned { knob, steps });
            }
            // A release in the same sample should end the gesture after its last turn.
            let mask = 1 << knob;
            if touch_changes & mask != 0 {
                out.push(Event::Touched {
                    knob,
                    on: current.touched & mask != 0,
                });
            }
        }
    }
}

fn button_edges(previous: &Controls, current: &Controls, out: &mut Vec<Event>) {
    let changed = previous.buttons ^ current.buttons;
    for button in Button::ALL {
        let mask = button.mask();
        if changed & mask != 0 {
            out.push(if current.buttons & mask != 0 {
                Event::Pressed(button)
            } else {
                Event::Released(button)
            });
        }
    }
}

fn wrapped_delta(previous: impl Into<i32>, current: impl Into<i32>, range: i32) -> i32 {
    let half = range / 2;
    (current.into() - previous.into() + half).rem_euclid(range) - half
}
