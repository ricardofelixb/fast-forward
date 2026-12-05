//! Project data and commands for Fast Forward.
#![forbid(unsafe_code)]

mod model;
mod values;

pub use model::{
    Command, CommandError, Document, FileError, LoopRegion, Note, Outcome, Project, Track,
};
pub use values::{Pitch, Ticks, ValueError};
