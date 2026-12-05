//! Project data and commands for Fast Forward.
#![forbid(unsafe_code)]

mod atomic_file;
mod model;
mod values;

pub use atomic_file::write_atomic;
pub use model::{
    Command, CommandError, Document, FileError, LoopRegion, Note, Outcome, Project, Track,
};
pub use values::{Pitch, Ticks, ValueError};
