//! Komplete Kontrol button LED reports.

use crate::{input::Button, models::Model};

const LED_COUNT: usize = 21;
const LED_REPORT_ID: u8 = 0x80;

/// Brightness of a button LED.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Level {
    /// Unlit.
    #[default]
    Off = 0x00,
    /// Dimly lit.
    Dim = 0x7c,
    /// Fully lit.
    Bright = 0x7f,
}

/// Button LED levels, all off by default.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Leds([Level; LED_COUNT]);

impl Button {
    /// Whether the reference layout assigns this button an LED.
    pub const fn has_led(self) -> bool {
        (self as usize) < LED_COUNT
    }
}

impl Leds {
    /// Set a button's brightness. Buttons without an LED are ignored.
    pub fn set(&mut self, button: Button, level: Level) {
        // PROTOCOL.md uses the input flag bit as the LED index for bits 0–20.
        if let Some(slot) = self.0.get_mut(button as usize) {
            *slot = level;
        }
    }
}

/// Build a complete LED report. The reference layout is shared by M32 and A-series.
pub fn report(_model: Model, leds: &Leds) -> Vec<u8> {
    let mut report = Vec::with_capacity(1 + LED_COUNT);
    report.push(LED_REPORT_ID);
    report.extend(leds.0.iter().map(|&level| level as u8));
    report
}
