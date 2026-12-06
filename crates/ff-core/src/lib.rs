//! Project data and commands for Fast Forward.
#![forbid(unsafe_code)]

mod atomic_file;
mod blocks;
mod model;
mod patch;
mod registry;
mod values;

pub use atomic_file::write_atomic;
pub use blocks::{
    BlockKind, BlockParam, BlockParamType, BlockSpec, FACTORY_SAMPLES, Modulation, NOTE_VELOCITY,
    VOICE_OUTPUT, block_catalog,
};
pub use model::{
    AudioClip, Clip, CommandError, Cursor, Document, FileError, Kit, LoopRegion, Master, Note,
    Outcome, Pad, Project, ResolvedSound, Return, Send, Sound, SoundOrigin, Sounding, Track,
    TrackKind, factory_kits,
};
pub use patch::{Block, Cable, Patch, factory_patches, init_patch};
pub use registry::{
    Argument, CLIP_GAIN, CLIP_LOOPS, Command, CommandSpec, Kind, PAN, ParamSpec, ParamType, VOLUME,
    registry,
};
pub use values::{Pitch, Ticks, ValueError};
