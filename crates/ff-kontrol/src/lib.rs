//! Komplete Kontrol keyboard protocol for Fast Forward.

#![forbid(unsafe_code)]

pub mod discovery;
pub mod input;
pub mod leds;
pub mod mode;
pub mod models;
pub mod setup;

pub use input::{Button, Controls, Decoder, Event, ReportError, encode, parse};
pub use leds::{Leds, Level, report};
pub use mode::{host_mode, midi_mode};
