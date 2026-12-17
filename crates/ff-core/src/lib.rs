//! Project data and commands for Fast Forward.
#![forbid(unsafe_code)]

mod atomic_file;
mod blocks;
mod catalog;
mod model;
mod patch;
mod registry;
mod scale;
mod values;

pub use atomic_file::write_atomic;
pub use blocks::{
    BlockKind, BlockParam, BlockParamType, BlockSpec, FACTORY_SAMPLES, Modulation, NOTE_VELOCITY,
    VOICE_OUTPUT, block_catalog,
};
pub use catalog::LIBRARY_PREFIX;
pub use catalog::{
    CatalogEntry, CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, CatalogPayload, KitHit,
    KitPreview, PreviewNote, PreviewPolicy, check_sound_name, factory_copy, factory_patches,
    init_patch,
};
pub use model::{
    AudioClip, AudioSwing, AutomationParam, AutomationScale, AutomationTarget, ClapSound,
    ClapTargetKey, Clip, CommandError, CompressorSettings, ControlOwner, Cursor, DetectorSource,
    Document, EQ_BAND_COUNT, EditPhase, EqBand, EqBandKind, EqControl, EqShape, FadeCurve,
    FileError, GestureId, Insert, InsertEffect, InsertKind, Kit, Lane, LoopRegion, Master, Note,
    Outcome, Pad, Point, PreparedTune, Project, Return, ReturnEffect, Send, Sounding, SwingGrid,
    Track, TrackKey, TrackKind, TuneSetting, block_automation_limit, split_eq_target,
    split_param_target,
};
pub use patch::{Block, Cable, Patch};
pub use registry::{
    AbSide, Argument, CLIP_GAIN, CLIP_LOOPS, CLIP_PITCH_CENTS, Command, CommandSpec, Kind,
    LIMITER_GAIN, OUTPUT_BUFFER_FRAMES, PAN, ParamSpec, ParamType, PreparedClapEdit, TEMPO, VOLUME,
    registry,
};
pub use scale::{
    Mode, PitchSet, Relation, Root, Round, Scale, pitch_name, shift_label, split_shift,
};
pub use values::{Pitch, Ticks, ValueError};
