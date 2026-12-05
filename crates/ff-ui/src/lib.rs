//! The keyboard-first Fast Forward window.
#![forbid(unsafe_code)]

mod font;
mod theme;
mod watch;

pub use font::{desktop_fonts, text_size};
pub use theme::Palette;
pub use watch::{AppearanceChange, AppearancePaths, AppearanceWatch};
