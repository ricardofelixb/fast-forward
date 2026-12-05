//! Project data and commands for Fast Forward.
#![forbid(unsafe_code)]

mod model;
mod values;

pub use model::{LoopRegion, Note, Project, Track};
pub use values::{Pitch, Ticks, ValueError};
