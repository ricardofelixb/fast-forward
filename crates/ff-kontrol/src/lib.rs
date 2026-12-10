//! Komplete Kontrol keyboard protocol for Fast Forward.

#![forbid(unsafe_code)]

pub mod discovery;
pub mod input;
pub mod models;
pub mod setup;

pub use input::{Button, Controls, Decoder, Event, ReportError, encode, parse};
