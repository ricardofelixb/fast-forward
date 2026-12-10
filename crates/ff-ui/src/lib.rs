//! The keyboard-first Fast Forward window.
#![forbid(unsafe_code)]

mod app;
mod drawer;
mod file_picker;
mod font;
mod keys;
pub mod live_meters;
mod mixer_view;
mod motion;
mod param_catalog;
mod patch_panel;
mod patch_picker;
pub mod piano_roll;
mod plugin_catalog;
mod prompt;
mod settings;
mod theme;
pub mod timeline;
mod track_list;
pub mod transport_bar;
mod watch;

pub use app::{App, UiOptions, run};
pub use file_picker::{FilePicker, FilePickerCompletion, FilePickerRequest};
pub use keys::shortcut_commands;

pub use font::{desktop_fonts, text_size};
pub use theme::Palette;
pub use watch::{AppearanceChange, AppearancePaths, AppearanceWatch};

/// Wayland application ID, shared with the desktop entry.
pub const APP_ID: &str = "fast-forward";
