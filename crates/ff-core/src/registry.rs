#![warn(clippy::wildcard_enum_match_arm)]

use std::{num::NonZeroU16, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{
    AutomationParam, CatalogKind, CatalogOrigin, Clip, CommandError, DetectorSource, EQ_BAND_COUNT,
    EqShape, FadeCurve, InsertKind, Mode, Pitch, Root, Round, Scale, SwingGrid, Ticks,
    model::inserts::{
        ATTACK_MS, EQ_FREQUENCY_HZ, EQ_GAIN_DB, EQ_Q, MAKEUP_DB, RATIO, RELEASE_MS, THRESHOLD_DB,
    },
};

/// Whether a command changes project data, acts on a session, or reads data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A project change that can be undone.
    Edit,
    /// An action on files or the running session.
    Session,
    /// A read-only request.
    Query,
}

/// The inputs and documentation for one command.
#[derive(Debug)]
pub struct CommandSpec {
    /// Full command name, including its group when present.
    pub name: &'static str,
    /// The command's effect.
    pub kind: Kind,
    /// A short description.
    pub summary: &'static str,
    /// Parameters in positional order, followed by named flags.
    pub params: &'static [ParamSpec],
    /// A working shell example.
    pub example: &'static str,
}

impl CommandSpec {
    /// Whether this command is only available in a running session.
    pub fn needs_app(&self) -> bool {
        matches!(
            self.name,
            "undo"
                | "redo"
                | "ab start"
                | "ab switch"
                | "ab match"
                | "ab keep"
                | "ab discard"
                | "ab status"
                | "save"
                | "open"
                | "quit"
                | "status"
                | "meters"
                | "play"
                | "stop"
                | "seek"
                | "track arm"
                | "patch audition"
                | "plugin show"
                | "kit audition"
                | "record"
                | "click on"
                | "click off"
                | "count-in on"
                | "count-in off"
                | "midi list"
                | "midi connect"
                | "midi rescan"
                | "audio buffer"
                | "input list"
                | "input select"
                | "input off"
                | "input status"
                | "hum enable"
                | "hum disable"
                | "hum status"
                | "cue enable"
                | "cue disable"
                | "cue list"
        )
    }

    /// Returns the top-level group and remaining command path. Ungrouped commands have an empty group.
    pub fn parts(&self) -> (&'static str, &'static str) {
        self.name.split_once(' ').unwrap_or(("", self.name))
    }
}

/// The syntax and validation for one parameter.
#[derive(Debug)]
pub struct ParamSpec {
    /// Argument key in the wire format.
    pub name: &'static str,
    /// The value type and any bounds.
    pub ty: ParamType,
    /// Whether the caller must supply this value.
    pub required: bool,
    /// The default as text, if any.
    pub default: Option<&'static str>,
    /// What the parameter controls.
    pub help: &'static str,
    /// How text clients pass the value.
    pub argument: Argument,
}

/// The placement of a parameter in a text command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Argument {
    /// One positional value.
    Positional,
    /// A named flag, with a metavar for its value.
    Flag(&'static str),
    /// A named flag that can be passed more than once; an array on the wire.
    RepeatFlag(&'static str),
    /// A named switch that takes no value on the command line.
    Switch,
    /// All remaining positional values; an array on the wire.
    Rest,
}

impl Argument {
    /// Whether this argument takes a list of values on the wire.
    pub fn is_list(self) -> bool {
        matches!(self, Self::Rest | Self::RepeatFlag(_))
    }
}

/// Scalar values understood by the registry.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ParamType {
    /// A track identifier such as t1.
    TrackId,
    /// A project-wide track insert identifier such as i1.
    InsertId,
    /// A track or effect identifier, such as t1 or i1.
    PluginTarget,
    /// A track or clip identifier, such as t1 or c1.
    TrackOrClip,
    /// A track ID, return ID or the literal master.
    ControlOwner,
    /// A compressor's internal signal or the ID of an external detector track.
    TrackOrInternal {
        /// Accepted alternative to a track ID.
        values: [&'static str; 1],
    },
    /// A project-wide note identifier such as n1.
    NoteId,
    /// A project-wide clip identifier such as c1.
    ClipId,
    /// An effect return identifier such as r1.
    ReturnId,
    /// A note name or MIDI pitch.
    Pitch,
    /// A decimal count of quarter notes.
    Beats,
    /// A nonnegative count of quarter notes from the start of the song.
    SongBeat,
    /// A finite decimal with inclusive bounds and a unit.
    Float {
        /// Lower bound.
        min: f64,
        /// Upper bound, if any.
        max: Option<f64>,
        /// Display unit.
        unit: &'static str,
    },
    /// A finite decimal with a range and unit determined by its automation target.
    AutomationValue,
    /// A whole number with inclusive bounds.
    Integer {
        /// Lower bound.
        min: i64,
        /// Upper bound.
        max: i64,
    },
    /// An unsigned 64-bit seed.
    Seed,
    /// A 1-based input channel number or `off`.
    InputChannel {
        /// Smallest channel number.
        min: u16,
        /// Largest channel number.
        max: u16,
        /// Accepted alternative to a channel number.
        values: [&'static str; 1],
    },
    /// An on/off switch.
    OnOff,
    /// Free text.
    Text,
    /// A number or a named block setting.
    BlockValue,
    /// A plain number or text interpreted by a CLAP instrument.
    ClapValue,
    /// One of the given strings.
    OneOf {
        /// Accepted strings.
        values: &'static [&'static str],
    },
    /// A file path.
    FilePath,
}

/// Which project version a live comparison is auditioning.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AbSide {
    /// The bookmarked project.
    A,
    /// The working project.
    B,
}

impl AbSide {
    /// Returns the other side of the comparison.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// A state edit prepared by the CLAP host before it enters document history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedClapEdit {
    /// The full instrument state after the edit.
    pub bytes: Arc<[u8]>,
    /// The host's parameter reply, which is not stored in the project.
    pub reply: Value,
}

macro_rules! commands {
    ($($variant:ident $({$($(#[$attr:meta])* $field:ident: $ty:ty => $param:expr),+ $(,)?
        $(; $($prepared:ident: $prepared_ty:ty),+)?})?
        => $name:literal, $kind:ident, $summary:literal, $example:literal;)*) => {
        /// An operation described by the registry.
        #[derive(Clone, Debug, PartialEq, Serialize)]
        #[serde(tag = "cmd", content = "args")]
        pub enum Command {
            $(#[doc = $summary] #[serde(rename = $name)] $variant $({
                $($(#[$attr])* #[doc = concat!("The `", stringify!($field), "` parameter.")] $field: $ty,)+
                $($(#[doc = concat!("The `", stringify!($prepared), "` value, set by edit preparation.")]
                  #[serde(skip)] $prepared: Option<$prepared_ty>,)+)?
            })?),*
        }
        enum Slot { $($variant),* }
        static SPECS: &[CommandSpec] = &[$(CommandSpec {
            name: $name, kind: Kind::$kind, summary: $summary, example: $example,
            params: &[$($($param),+)?],
        }),*];

        impl Command {
            /// Returns this operation's unique registry entry.
            pub fn spec(&self) -> &'static CommandSpec {
                &SPECS[match self { $(Self::$variant { .. } => Slot::$variant),* } as usize]
            }
        }

        fn build(spec: &CommandSpec, mut args: Map<String, Value>) -> Result<Command, CommandError> {
            let cmd = match spec.name {
                $($name => Command::$variant $({$($field: field(&mut args, $param.name)?,)+ $($($prepared: None,)+)?})?,)*
                _ => return Err(unknown_command(spec.name)),
            };
            Ok(cmd)
        }
    };
}

const fn param(
    name: &'static str,
    ty: ParamType,
    required: bool,
    default: Option<&'static str>,
    argument: Argument,
    help: &'static str,
) -> ParamSpec {
    ParamSpec {
        name,
        ty,
        required,
        default,
        help,
        argument,
    }
}

use Argument::{Flag, Positional, Rest};
use ParamType::{Beats, ClipId, Float, Integer, NoteId, OnOff, Text, TrackId};

/// Valid project tempo in beats per minute.
pub const TEMPO: std::ops::RangeInclusive<f64> = 20.0..=400.0;
/// Valid gain in dB for tracks, returns, sends and the master.
pub const VOLUME: std::ops::RangeInclusive<f64> = -60.0..=6.0;
/// Valid input boost in dB for the master limiter.
pub const LIMITER_GAIN: std::ops::RangeInclusive<f64> = 0.0..=18.0;
/// Valid pan from hard left to hard right.
pub const PAN: std::ops::RangeInclusive<f64> = -1.0..=1.0;
pub(crate) const VELOCITY: std::ops::RangeInclusive<u8> = 1..=127;
pub(crate) const TIMING_AMOUNT: std::ops::RangeInclusive<f64> = 0.0..=100.0;
const MAX_GENERATION_BARS: i64 = u32::MAX as i64;
const MAX_GENERATION_CFG: f64 = f32::MAX as f64;
/// Accepted audio clip gain in decibels.
pub const CLIP_GAIN: std::ops::RangeInclusive<f64> = -60.0..=12.0;
/// Allowed audio clip pitch shift in cents.
pub const CLIP_PITCH_CENTS: std::ops::RangeInclusive<i32> = -1200..=1200;
/// Accepted repeat counts for `clip loop`, including the first pass.
pub const CLIP_LOOPS: std::ops::RangeInclusive<u32> = 1..=1000;
const TRACK: ParamSpec = param("track", TrackId, true, None, Positional, "Track ID");
const INSERT: ParamSpec = param(
    "insert",
    ParamType::InsertId,
    true,
    None,
    Positional,
    "Insert ID",
);
const PLUGIN_TARGET: ParamSpec = param(
    "target",
    ParamType::PluginTarget,
    true,
    None,
    Positional,
    "Track ID for an instrument, or effect ID for a track, return or master effect",
);
const EQ_BAND: ParamSpec = param(
    "band",
    Integer {
        min: 1,
        max: EQ_BAND_COUNT as i64,
    },
    true,
    None,
    Positional,
    "Band number, counting from 1",
);

const fn optional_float(
    name: &'static str,
    range: std::ops::RangeInclusive<f64>,
    unit: &'static str,
    help: &'static str,
) -> ParamSpec {
    param(
        name,
        Float {
            min: *range.start(),
            max: Some(*range.end()),
            unit,
        },
        false,
        None,
        Flag("NUMBER"),
        help,
    )
}

const RETURN: ParamSpec = param(
    "return",
    ParamType::ReturnId,
    true,
    None,
    Positional,
    "Return ID",
);
const CLIP: ParamSpec = param("clip", ClipId, true, None, Positional, "Clip ID");
const FADE_BEATS: ParamType = Float {
    min: 0.0,
    max: None,
    unit: "beats",
};
const CLIP_TRACK: ParamSpec = param(
    "track",
    TrackId,
    false,
    None,
    Flag("T"),
    "Destination track ID; defaults to the source track",
);
/// Accepted output buffer sizes in frames.
pub const OUTPUT_BUFFER_FRAMES: std::ops::RangeInclusive<u32> = 32..=2048;
const BUFFER_TYPE: ParamType = Integer {
    min: *OUTPUT_BUFFER_FRAMES.start() as i64,
    max: *OUTPUT_BUFFER_FRAMES.end() as i64,
};
const BUFFER: ParamSpec = param(
    "buffer",
    BUFFER_TYPE,
    false,
    None,
    Flag("FRAMES"),
    "Requested audio buffer in frames (32 to 2048); defaults to the saved choice or 256",
);
const NO_AUDIO: ParamSpec = param(
    "no-audio",
    OnOff,
    false,
    Some("off"),
    Argument::Switch,
    "Run the playback clock without sound",
);
const NO_MIDI: ParamSpec = param(
    "no-midi",
    OnOff,
    false,
    Some("off"),
    Argument::Switch,
    "Disable MIDI input",
);
const AUTOMATION_OWNER: ParamSpec = param(
    "track",
    ParamType::ControlOwner,
    true,
    None,
    Positional,
    "Mixer strip ID: tN, rN or master",
);
const AUTOMATION_TARGET: ParamSpec = text(
    "target",
    "Control to automate; CLAP uses param:<id|name|module/name> with an <insert>. prefix for inserts. See automation targets.",
);
const AUTOMATION_BEAT: ParamSpec = param(
    "beat",
    ParamType::SongBeat,
    true,
    None,
    Positional,
    "Breakpoint position in song beats",
);
const NOTE: ParamSpec = param("note", NoteId, true, None, Positional, "Note ID");
const FROM: ParamSpec = param(
    "from",
    Beats,
    false,
    None,
    Flag("B"),
    "Include notes starting at this beat or later",
);
const TO: ParamSpec = param(
    "to",
    Beats,
    false,
    None,
    Flag("B"),
    "Exclude notes starting at this beat or later",
);
const VELOCITY_TYPE: ParamType = Integer {
    min: *VELOCITY.start() as i64,
    max: *VELOCITY.end() as i64,
};

const CLIP_LOOPS_TYPE: ParamType = Integer {
    min: *CLIP_LOOPS.start() as i64,
    max: *CLIP_LOOPS.end() as i64,
};

const MEASURE_TRACK: ParamSpec = param(
    "track",
    TrackId,
    false,
    None,
    Flag("T"),
    "Measure one track even if muted; defaults to the mix",
);
const MEASURE_PAD: ParamSpec = param(
    "pad",
    Text,
    false,
    None,
    Flag("PAD"),
    "Measure one kit pad by MIDI number, note name or label; requires --track",
);
const MEASURE_RETURN: ParamSpec = param(
    "return",
    ParamType::ReturnId,
    false,
    None,
    Flag("R"),
    "Measure one return fed by audible tracks, without the master",
);
const AUDIO_FROM: ParamSpec = param(
    "from",
    Beats,
    false,
    None,
    Flag("B"),
    "First beat to keep; defaults to zero",
);
const AUDIO_TO: ParamSpec = param(
    "to",
    Beats,
    false,
    None,
    Flag("B"),
    "End beat before the tail; defaults to the last note end",
);
const AUDIO_TAIL: ParamSpec = param(
    "tail",
    Float {
        min: 0.0,
        max: None,
        unit: "seconds",
    },
    false,
    None,
    Flag("SECONDS"),
    "Override the automatic release tail",
);

const PATCH: ParamSpec = text("patch", "Patch name");
const PATCH_NAME: ParamSpec = text("name", "Patch name");
const KIT: ParamSpec = text("kit", "Kit reference");
const PAD_NOTE: ParamSpec = param(
    "note",
    ParamType::Pitch,
    true,
    None,
    Positional,
    "Receive note name or MIDI pitch",
);
const SOURCE: ParamSpec = text("from", "Source endpoint as block.port");
const TARGET: ParamSpec = text("to", "Target endpoint as block.port");

const LIBRARY_COPY_NAME: ParamSpec = param(
    "as",
    Text,
    false,
    None,
    Flag("NAME"),
    "Name of the sound library copy; requires omitting the file",
);

const LIBRARY_REPLACE: ParamSpec = param(
    "replace",
    OnOff,
    false,
    Some("off"),
    Argument::Switch,
    "Replace an existing sound in the personal library; requires omitting the file",
);

const fn text(name: &'static str, help: &'static str) -> ParamSpec {
    param(name, Text, true, None, Positional, help)
}

commands! {
    TrackAdd {
        name: Option<String> => param("name", Text, false, None, Positional, "Track name; defaults to its ID"),
        patch: Option<String> => param("patch", Text, false, None, Flag("PATCH"), "Patch or kit reference; defaults to init"),
        audio: bool => param("audio", OnOff, false, Some("off"), Argument::Switch, "Add an audio track instead of a note track"),
        position: Option<usize> => param("position", Integer { min: 1, max: i64::MAX }, false, None, Flag("POSITION"), "Position counting from 1; omit to append"),
    } => "track add", Edit, "Add a track", "fast-forward track add drums --audio";
    TrackPatch {
        track: String => TRACK,
        patch: String => text("patch", "Patch ID from fast-forward patch list, kit reference, or bare name"),
    } => "track patch", Edit, "Assign a patch or kit to a note track", "fast-forward track patch t1 factory:init";
    TrackPlugin {
        track: String => TRACK,
        plugin: String => text("plugin", "CLAP descriptor ID from fast-forward plugin list"),
    } => "track plugin", Edit, "Assign an installed CLAP instrument to a note track", "fast-forward track plugin t1 ff.fixture";
    KitNew {
        name: String => text("name", "New kit name"),
        from: Option<String> => param("from", Text, false, None, Flag("KIT"), "Existing kit to copy without copying its patches"),
    } => "kit new", Edit, "Create an empty kit or copy one", "fast-forward kit new beats";
    KitList => "kit list", Query, "List kits, their tracks and pads", "fast-forward kit list";
    KitShow { kit: String => KIT }
        => "kit show", Query, "Show a kit's tracks and pad map", "fast-forward kit show beats";
    KitImport {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the kit file"),
        r#as: Option<String> => param("as", Text, false, None, Flag("NAME"), "Import the kit under a different name"),
    } => "kit import", Edit, "Import a kit file and its bundled patches", "fast-forward kit import beats.json --as new-beats";
    KitExport {
        kit: String => KIT,
        file: Option<String> => param("file", ParamType::FilePath, false, None, Positional, "Path of the new kit file; omit to save to the sound library"),
        r#as: Option<String> => LIBRARY_COPY_NAME,
        replace: bool => LIBRARY_REPLACE,
    } => "kit export", Session, "Export a kit and its project patches to a JSON file", "fast-forward kit export beats beats.json";
    KitAudition {
        kit: String => KIT,
        pad: Option<Pitch> => param("pad", ParamType::Pitch, false, None, Flag("NOTE"), "Pad receive note or MIDI pitch; omit to hear a two-second phrase"),
    } => "kit audition", Session, "Play a kit or one pad without changing the project", "fast-forward kit audition beats --pad C2";
    KitRename { kit: String => KIT, name: String => text("name", "New kit name") }
        => "kit rename", Edit, "Rename a kit and update its tracks", "fast-forward kit rename beats groove";
    KitRemove { kit: String => KIT }
        => "kit remove", Edit, "Remove an unassigned project kit or a library kit", "fast-forward kit remove beats";
    KitPadSet {
        kit: String => KIT,
        note: Pitch => PAD_NOTE,
        patch: String => PATCH,
        pitch: Option<Pitch> => param("pitch", ParamType::Pitch, false, None, Flag("P"), "Play pitch; keeps the existing pitch or starts at C4"),
        label: Option<String> => param("label", Text, false, None, Flag("L"), "Pad label; keeps the existing label or starts with the patch name"),
    } => "kit pad set", Edit, "Add a pad or replace its patch", "fast-forward kit pad set beats C2 init --pitch C3 --label Kick";
    KitPadRemove { kit: String => KIT, note: Pitch => PAD_NOTE }
        => "kit pad remove", Edit, "Remove a pad by receive note", "fast-forward kit pad remove beats C2";
    PatchNew {
        name: String => PATCH_NAME,
        from: Option<String> => param("from", Text, false, None, Flag("PATCH"), "Existing patch to copy"),
    } => "patch new", Edit, "Create an empty patch or copy one", "fast-forward patch new mypad --from init";
    PatchImport {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the patch file"),
        r#as: Option<String> => param("as", Text, false, None, Flag("NAME"), "Import under a different name"),
    } => "patch import", Edit, "Import a patch file into the project", "fast-forward patch import pad.json --as warm";
    PatchExport {
        patch: String => PATCH,
        file: Option<String> => param("file", ParamType::FilePath, false, None, Positional, "Path of the new patch file; omit to save to the sound library"),
        r#as: Option<String> => LIBRARY_COPY_NAME,
        replace: bool => LIBRARY_REPLACE,
    } => "patch export", Session, "Export one patch to a JSON file", "fast-forward patch export init init.json";
    PatchAudition {
        patch: String => text("patch", "Sound ID from fast-forward patch list, or a bare name"),
        pitch: Option<Pitch> => param("pitch", ParamType::Pitch, false, None, Flag("P"), "Patch note or kit receive pad; melodic default: C4"),
        vel: Option<u8> => param("vel", VELOCITY_TYPE, false, None, Flag("N"), "Patch only: MIDI velocity from 1 to 127; default: 100"),
        length: Option<Ticks> => param("length", Beats, false, None, Flag("B"), "Patch only: length in beats; melodic default: 1"),
        track: Option<String> => param("track", Text, false, None, Flag("T"), "Patch only: use this track's volume, even if muted"),
    } => "patch audition", Session, "Hear a patch note or a two-second kit beat without changing the project", "fast-forward patch audition factory:pad --pitch C3";
    PatchRemove { name: String => text("name", "Project patch name or library:NAME") }
        => "patch remove", Edit, "Remove an unused project patch or a library patch", "fast-forward patch remove mypad";
    PatchRename { name: String => PATCH_NAME, new: String => text("new", "New patch name") }
        => "patch rename", Edit, "Rename a patch and update its tracks", "fast-forward patch rename mypad warm";
    BlockAdd {
        patch: String => PATCH,
        kind: String => text("kind", "Block kind from fast-forward blocks"),
        id: Option<String> => param("id", Text, false, None, Flag("ID"), "Block ID; defaults to the first free numbered ID"),
    } => "block add", Edit, "Add a block to a patch", "fast-forward block add mypad osc --id osc2";
    BlockRemove { patch: String => PATCH, block: String => text("block", "Block ID") }
        => "block remove", Edit, "Remove a block and its cables", "fast-forward block remove mypad osc2";
    BlockSet {
        patch: String => PATCH,
        parameter: String => text("parameter", "Parameter as block.param"),
        value: Value => param("value", ParamType::BlockValue, true, None, Positional, "Value from the block catalog"),
    } => "block set", Edit, "Set a block parameter", "fast-forward block set mypad osc2.detune 9";
    SampleSet {
        patch: String => PATCH,
        block: String => text("block", "Sampler block ID"),
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file or factory sample reference"),
    } => "sample set", Edit, "Assign an audio file to a sampler block", "fast-forward sample set mypad sampler1 choir.wav";
    CableAdd {
        patch: String => PATCH, from: String => SOURCE, to: String => TARGET,
        amount: Option<f64> => param("amount", Float { min: -f64::MAX, max: None, unit: "" }, false, None, Flag("A"), "Modulation depth; defaults to 1 for modulation ports"),
    } => "cable add", Edit, "Connect two ports", "fast-forward cable add mypad osc2.out filter1.in";
    CableRemove { patch: String => PATCH, from: String => SOURCE, to: String => TARGET }
        => "cable remove", Edit, "Disconnect two ports", "fast-forward cable remove mypad osc2.out filter1.in";
    Blocks => "blocks", Query, "List voice and track blocks and their parameters", "fast-forward blocks";
    AudioInfo {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
    } => "audio info", Query, "Inspect a WAV, FLAC, MP3 or Ogg Vorbis file", "fast-forward audio info drums/kick.wav --json";
    AudioMeasure {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
        from: f64 => param("from", Float { min: 0.0, max: None, unit: "seconds" }, false, Some("0"), Flag("SECONDS"), "Start of the range in seconds"),
        to: Option<f64> => param("to", Float { min: 0.0, max: None, unit: "seconds" }, false, None, Flag("SECONDS"), "End of the range in seconds; omit to read through the end"),
    } => "audio measure", Query, "Measure levels, brightness and band balance in a WAV, FLAC, MP3 or Ogg Vorbis file", "fast-forward audio measure take.wav --json";
    AudioTempo {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
        near: Option<f64> => param("near", Float { min: 0.0, max: None, unit: "BPM" }, false, None, Flag("BPM"), "Expected tempo; search within a third of this value"),
    } => "audio tempo", Query, "Estimate an audio file's steady tempo and first onset", "fast-forward audio tempo take.wav --near 110 --json";
    AudioScale {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
    } => "audio scale", Query, "Estimate an audio file's key and tuning", "fast-forward audio scale take.wav --json";
    AudioFundamental {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
    } => "audio fundamental", Query, "Measure an audio file's settled pitch", "fast-forward audio fundamental take.wav --json";
    AudioCompare {
        a: String => param("a", ParamType::FilePath, true, None, Positional, "Path of the first audio file"),
        b: String => param("b", ParamType::FilePath, true, None, Positional, "Path of the second audio file"),
        window: f64 => param("window", Float { min: 0.0, max: None, unit: "beats" }, false, Some("4"), Flag("BEATS"), "Length of each window in beats"),
        from: f64 => param("from", Float { min: 0.0, max: None, unit: "beats" }, false, Some("0"), Flag("BEAT"), "Song beat at the start of both files"),
    } => "audio compare", Query, "Compare two audio files in beat windows at the project tempo", "fast-forward audio compare before.wav after.wav --json";
    AudioBuffer {
        frames: u32 => param("frames", BUFFER_TYPE, true, None, Positional, "Requested output buffer in frames (32 to 2048)"),
    } => "audio buffer", Session, "Reopen the live audio output and remember the buffer size", "fast-forward audio buffer 32";
    AudioImport {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the audio file"),
        track: Option<String> => param("track", TrackId, false, None, Flag("T"), "Audio track; defaults to a new track"),
        start: Option<Ticks> => param("start", Beats, false, Some("0"), Flag("B"), "Start in beats"),
        length: Option<Ticks> => param("length", Beats, false, None, Flag("B"), "Length in beats; defaults to the file duration");
        seconds: f64, source_stem: String
    } => "audio import", Edit, "Import an audio file as a clip", "fast-forward audio import ~/samples/loop.wav --track t2 --start 8";
    AudioOffset {
        clip: String => CLIP,
        seconds: f64 => param("seconds", Float { min: 0.0, max: None, unit: "s" }, true, None, Positional, "Start within the source file in seconds"),
    } => "audio offset", Edit, "Set where an audio clip starts in its source file", "fast-forward audio offset c4 0.35";
    AudioGain {
        clip: String => CLIP,
        db: f64 => param("db", Float { min: *CLIP_GAIN.start(), max: Some(*CLIP_GAIN.end()), unit: "dB" }, true, None, Positional, "Clip gain in decibels"),
    } => "audio gain", Edit, "Set the gain of an audio clip", "fast-forward audio gain c4 -4.5";
    AudioSourceTempo {
        clip: String => CLIP,
        bpm: Option<f64> => param("bpm", Float { min: *TEMPO.start(), max: Some(*TEMPO.end()), unit: "BPM" }, false, None, Positional, "Source BPM; omit to restore native-speed playback"),
    } => "audio source-tempo", Edit, "Set or clear the source tempo of an audio clip", "fast-forward audio source-tempo c4 125";
    AudioSwing {
        clip: String => CLIP,
        grid: SwingGrid => param("grid", ParamType::OneOf { values: SwingGrid::VALUES }, true, None, Flag("GRID"), "Eighth or sixteenth note grid"),
        amount: f64 => param("amount", Float { min: *TIMING_AMOUNT.start(), max: Some(*TIMING_AMOUNT.end()), unit: "percent" }, true, None, Flag("PERCENT"), "Swing amount: 0 is straight, 100 is triplet feel"),
    } => "audio swing", Edit, "Delay every second grid step of an audio clip", "fast-forward audio swing c4 --grid 1/16 --amount 60";
    AudioPitch {
        clip: String => CLIP,
        semitones: i32 => param("semitones", Integer { min: -12, max: 12 }, true, None, Positional, "Pitch shift in semitones; zero without cents clears it"),
        cents: i32 => param("cents", Integer { min: -99, max: 99 }, false, Some("0"), Flag("N"), "Additional cents; total shift must stay within one octave"),
    } => "audio pitch", Edit, "Shift an audio clip's pitch without changing its speed", "fast-forward audio pitch c3 -2 --cents 15";
    AudioFade {
        clip: String => CLIP,
        #[serde(rename = "in")]
        fade_in: Option<f64> => param("in", FADE_BEATS, false, None, Flag("BEATS"), "Fade in on the first pass; zero removes it"),
        #[serde(rename = "out")]
        fade_out: Option<f64> => param("out", FADE_BEATS, false, None, Flag("BEATS"), "Fade out on the last pass; zero removes it"),
        curve: Option<FadeCurve> => param("curve", ParamType::OneOf { values: &["linear", "equal_power", "exponential"] }, false, None, Flag("CURVE"), "Fade curve; new clips use equal_power"),
    } => "audio fade", Edit, "Set an audio clip's fade in, fade out and curve", "fast-forward audio fade c4 --in 0.5 --out 2 --curve equal_power";
    AudioCrossfade {
        clip: String => CLIP,
        beats: f64 => param("beats", FADE_BEATS, true, None, Positional, "Crossfade length in beats; zero removes it"),
    } => "audio crossfade", Edit, "Crossfade an audio clip with the clip ending where it starts", "fast-forward audio crossfade c5 1";
    AudioList => "audio list", Query, "List audio files used by the project", "fast-forward audio list --json";
    PatchList {
        category: Option<String> => param("category", Text, false, None, Flag("CATEGORY"), "Match a catalog category"),
        kind: Option<CatalogKind> => param("kind", ParamType::OneOf { values: &["patch", "kit"] }, false, None, Flag("KIND"), "Match a sound kind"),
        origin: Option<CatalogOrigin> => param("origin", ParamType::OneOf { values: &["factory", "project", "library"] }, false, None, Flag("ORIGIN"), "Match a sound origin"),
        search: Option<String> => param("search", Text, false, None, Flag("TEXT"), "Match all words across name, category and tags, ignoring case"),
    } => "patch list", Query, "List and filter patches and kits with their tracks and pad usage", "fast-forward patch list --category pad --search reverb";
    PatchShow { patch: String => text("patch", "Patch name, factory:<name>, or library:<name>") }
        => "patch show", Query, "Show blocks, settings and cables", "fast-forward patch show init";
    PluginList {
        kind: Option<String> => param("kind", ParamType::OneOf { values: &["instrument", "effect"] }, false, None, Flag("KIND"), "Match a declared plugin kind"),
    } => "plugin list", Query, "List installed CLAP instruments and effects by descriptor ID", "fast-forward plugin list --json";
    PluginParamList {
        #[serde(alias = "track")]
        target: String => PLUGIN_TARGET,
        find: Option<String> => param("find", Text, false, None, Flag("TEXT"), "Match all words across parameter name and module, ignoring case"),
        automatable: bool => param("automatable", OnOff, false, Some("off"), Argument::Switch, "Only show writable, automatable parameters"),
    } => "plugin param list", Query, "List visible parameters and values for a CLAP instrument or effect", "fast-forward plugin param list t1 --find amp --json";
    PluginParamGet {
        #[serde(alias = "track")]
        target: String => PLUGIN_TARGET,
        param: String => param("param", Text, true, None, Positional, "Parameter ID, name or module/name"),
    } => "plugin param get", Query, "Read one parameter from a CLAP instrument or effect", "fast-forward plugin param get t1 Amp/Level --json";
    PluginParamSet {
        #[serde(alias = "track")]
        target: String => PLUGIN_TARGET,
        param: String => param("param", Text, true, None, Positional, "Parameter ID, name or module/name"),
        value: String => param("value", ParamType::ClapValue, true, None, Positional, "Plain value in the plugin's units, or plugin text with --text"),
        text: bool => param("text", OnOff, false, Some("off"), Argument::Switch, "Let the plugin convert the value from text");
        state: PreparedClapEdit
    } => "plugin param set", Edit, "Set a CLAP parameter and save it in the plugin state", "fast-forward plugin param set t1 Amp/Level 0.25 --json";
    PluginPresetList {
        #[serde(alias = "track")]
        target: String => PLUGIN_TARGET,
        find: Option<String> => param("find", Text, false, None, Flag("TEXT"), "Match all words across preset name, category, collection and features, ignoring case"),
        #[serde(rename = "no-wait")]
        no_wait: bool => param("no-wait", OnOff, false, Some("off"), Argument::Switch, "Return immediately if the preset index is not ready"),
    } => "plugin preset list", Query, "List presets for a CLAP instrument or effect", "fast-forward plugin preset list i1 --find delay --json";
    PluginPresetLoad {
        #[serde(alias = "track")]
        target: String => PLUGIN_TARGET,
        preset: String => param("preset", Text, true, None, Positional, "Preset ref from plugin preset list, or a case-insensitive name");
        state: PreparedClapEdit
    } => "plugin preset load", Edit, "Load a preset into a CLAP instrument or effect and save its state", "fast-forward plugin preset load i1 plugin#long --json";
    PluginPresetFolderSet {
        plugin: String => param("plugin", Text, true, None, Positional, "CLAP plugin ID"),
        folder: String => param("folder", ParamType::FilePath, true, None, Positional, "Existing preset folder"),
    } => "plugin preset folder set", Session, "Register a user preset folder for a CLAP plugin", "fast-forward plugin preset folder set ff.fixture.folder ./presets";
    PluginPresetFolderRemove {
        plugin: String => param("plugin", Text, true, None, Positional, "CLAP plugin ID"),
    } => "plugin preset folder remove", Session, "Remove a CLAP plugin's preset folder registration", "fast-forward plugin preset folder remove ff.fixture.folder";
    PluginPresetFolderList => "plugin preset folder list", Session, "List registered CLAP preset folders", "fast-forward plugin preset folder list --json";
    PluginInfo { target: String => PLUGIN_TARGET }
        => "plugin info", Query, "Show a CLAP instrument or effect's metadata and latency", "fast-forward plugin info i1 --json";
    PluginShow { target: String => PLUGIN_TARGET }
        => "plugin show", Session, "Open or raise the embedded X11 editor of a live CLAP plugin", "fast-forward plugin show i1";
    ClipAdd {
        track: String => TRACK,
        start: Ticks => param("start", Beats, true, None, Positional, "Start in beats"),
        length: Ticks => param("length", Beats, true, None, Positional, "Length in beats"),
    } => "clip add", Edit, "Add an empty clip", "fast-forward clip add t1 8 4";
    ClipList { track: Option<String> => param("track", TrackId, false, None, Positional, "List clips on one track; defaults to all tracks") }
        => "clip list", Query, "List clips and their note counts", "fast-forward clip list";
    ClipMute {
        clip: String => CLIP,
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; omit to toggle"),
    } => "clip mute", Edit, "Set or toggle clip mute", "fast-forward clip mute c1";
    ClipSplit {
        clip: String => CLIP,
        beat: Ticks => param("beat", Beats, true, None, Positional, "Song beat strictly inside the clip"),
    } => "clip split", Edit, "Split a clip at a song beat and return both clip IDs", "fast-forward clip split c1 2";
    ClipRemove { clip: Vec<String> => param("clip", ClipId, true, None, Rest, "One or more clip IDs") }
        => "clip remove", Edit, "Remove clips and their notes by ID", "fast-forward clip remove c1";
    ClipMove {
        clip: String => CLIP,
        start: Ticks => param("start", Beats, true, None, Positional, "New start in beats"),
        track: Option<String> => CLIP_TRACK,
    } => "clip move", Edit, "Move a clip and its notes", "fast-forward clip move c2 32 --track t2";
    ClipCopy {
        clip: String => CLIP,
        start: Ticks => param("start", Beats, true, None, Positional, "New start in beats"),
        track: Option<String> => CLIP_TRACK,
        ; snapshot: Box<Clip>
    } => "clip copy", Edit, "Copy a clip and its notes with new IDs", "fast-forward clip copy c1 16";
    ClipLength {
        clip: String => CLIP,
        length: Ticks => param("length", Beats, true, None, Positional, "New pass length in beats"),
    } => "clip length", Edit, "Set the length of one pass through a clip", "fast-forward clip length c1 8";
    ClipSpan {
        clip: String => CLIP,
        span: Ticks => param("span", Beats, true, None, Positional, "New arrangement duration in beats"),
    } => "clip span", Edit, "Trim or repeat a clip without changing its content", "fast-forward clip span c1 10";
    ClipLoop {
        clip: String => CLIP,
        count: u32 => param("count", CLIP_LOOPS_TYPE, true, None, Positional, "Number of times the clip plays"),
    } => "clip loop", Edit, "Set how many times a clip plays", "fast-forward clip loop c1 4";
    NoteAdd {
        track: String => TRACK,
        pitch: Pitch => param("pitch", ParamType::Pitch, true, None, Positional, "Note name or MIDI pitch"),
        start: Ticks => param("start", Beats, true, None, Positional, "Start in beats"),
        length: Ticks => param("length", Beats, true, None, Positional, "Length in beats"),
        vel: u8 => param("vel", VELOCITY_TYPE, false, Some("100"), Flag("N"), "MIDI velocity from 1 to 127"),
    } => "note add", Edit, "Add a note", "fast-forward note add t1 C4 0 1 --vel 90";
    TempoSet { bpm: f64 => param("bpm", Float { min: *TEMPO.start(), max: Some(*TEMPO.end()), unit: "BPM" }, true, None, Positional, "Beats per minute") }
        => "tempo set", Edit, "Set the tempo", "fast-forward tempo set 100";
    ScaleSet {
        root: Root => param("root", ParamType::OneOf { values: Root::VALUES }, true, None, Positional, "Root note spelling"),
        mode: Mode => param("mode", ParamType::OneOf { values: Mode::VALUES }, true, None, Positional, "Scale mode"),
    } => "scale set", Edit, "Set the song scale", "fast-forward scale set D minor";
    ScaleClear => "scale clear", Edit, "Clear the song scale", "fast-forward scale clear";
    ScaleCheck {
        track: Option<String> => param("track", TrackId, false, None, Positional, "Check only this pitched note track"),
    } => "scale check", Query, "List notes outside the song scale", "fast-forward scale check t1 --json";
    ScaleDetect {
        target: String => param("target", ParamType::TrackOrClip, true, None, Positional, "Track or clip ID"),
    } => "scale detect", Query, "Detect the musical key of a track or clip", "fast-forward scale detect c1 --json";
    TuneDetect {
        target: String => param("target", ParamType::TrackOrClip, true, None, Positional, "Audio clip or native instrument track ID"),
        pad: Option<Pitch> => param("pad", ParamType::Pitch, false, None, Flag("NOTE"), "Required for kits: pad receive note or MIDI pitch"),
    } => "tune detect", Query, "Measure the settled pitch of a clip, pad or native instrument", "fast-forward tune detect c3 --json";
    TuneSet {
        target: String => param("target", ParamType::TrackOrClip, true, None, Positional, "Audio clip or kit/sampler track ID"),
        pad: Option<Pitch> => param("pad", ParamType::Pitch, false, None, Flag("NOTE"), "Required for kits: pad receive note or MIDI pitch"),
        to: String => param("to", Text, false, Some("root"), Flag("PITCH"), "Nearest song root octave, or an exact note name or MIDI pitch"),
        ; resolved: crate::PreparedTune
    } => "tune set", Edit, "Tune a clip, kit pad or sampler to a measured pitch target", "fast-forward tune set t1 --pad C2 --to root";
    ScaleReport => "scale report", Query, "Detect keys across the song and compare them with its scale", "fast-forward scale report --json";
    ScaleMatch {
        clip: String => CLIP,
        ; resolved: (Scale, i32)
    } => "scale match", Edit, "Match an audio clip's tonic and tuning to the song root", "fast-forward scale match c3";
    ScaleFix {
        track: String => TRACK,
        note: Option<Vec<String>> => param("note", NoteId, false, None, Rest, "Fix only these note IDs"),
        round: Round => param("round", ParamType::OneOf { values: Round::VALUES }, false, Some("down"), Flag("DIRECTION"), "Direction for pitches halfway between scale degrees"),
    } => "scale fix", Edit, "Snap off-scale notes to the song scale", "fast-forward scale fix t1 n1 --round up";
    LoopSet {
        start: Ticks => param("start", Beats, true, None, Positional, "First beat of the loop"),
        end: Ticks => param("end", Beats, true, None, Positional, "End beat, after start"),
    } => "loop set", Edit, "Set the loop range", "fast-forward loop set 0 4";
    LoopOn => "loop on", Edit, "Enable looping", "fast-forward loop on";
    LoopOff => "loop off", Edit, "Disable looping", "fast-forward loop off";
    InsertAdd {
        track: String => TRACK,
        kind: InsertKind => param("kind", ParamType::OneOf { values: &["eq", "compressor", "clap"] }, true, None, Positional, "Effect type"),
        plugin: Option<String> => param("plugin", Text, false, None, Flag("ID"), "CLAP effect descriptor ID (required for clap only)"),
    } => "track insert add", Edit, "Append an insert to a track", "fast-forward track insert add t1 eq";
    InsertList { track: String => TRACK }
        => "track insert list", Query, "List a track's inserts in signal order", "fast-forward track insert list t1";
    InsertMove {
        track: String => TRACK,
        insert: String => INSERT,
        position: usize => param("position", Integer { min: 1, max: i64::MAX }, true, None, Positional, "Final position in the chain, counting from 1"),
    } => "track insert move", Edit, "Move an insert in a track's chain", "fast-forward track insert move t1 i1 2";
    InsertRemove { track: String => TRACK, insert: String => INSERT }
        => "track insert remove", Edit, "Remove an insert from a track", "fast-forward track insert remove t1 i1";
    InsertBypass {
        track: String => TRACK,
        insert: String => INSERT,
        on: bool => param("on", OnOff, true, None, Positional, "Whether the insert is bypassed"),
    } => "track insert bypass", Edit, "Set whether an insert is bypassed", "fast-forward track insert bypass t1 i1 on";
    InsertEq {
        track: String => TRACK,
        insert: String => INSERT,
        band: u8 => EQ_BAND,
        shape: Option<EqShape> => param("shape", ParamType::OneOf { values: &["low_shelf", "peak", "high_shelf", "high_pass", "low_pass"] }, false, None, Flag("SHAPE"), "Shape: shelves, peak, or high-pass and low-pass"),
        #[serde(rename = "frequency-hz")]
        frequency_hz: Option<f64> => optional_float("frequency-hz", EQ_FREQUENCY_HZ, "Hz", "Peak centre, shelf midpoint or -3 dB corner"),
        #[serde(rename = "gain-db")]
        gain_db: Option<f64> => optional_float("gain-db", EQ_GAIN_DB, "dB", "Boost or cut"),
        q: Option<f64> => optional_float("q", EQ_Q, "", "Quality factor for a peak band"),
        #[serde(rename = "slope")]
        slope_db: Option<u8> => param("slope", Integer { min: 12, max: 48 }, false, None, Flag("DB"), "High-pass or low-pass slope in dB per octave"),
    } => "track insert eq", Edit, "Edit one band of an EQ insert", "fast-forward track insert eq t1 i1 1 --shape high_pass --frequency-hz 80 --slope 24";
    InsertCompressor {
        track: String => TRACK,
        insert: String => INSERT,
        #[serde(rename = "threshold-db")]
        threshold_db: Option<f64> => optional_float("threshold-db", THRESHOLD_DB, "dBFS", "Compression threshold"),
        ratio: Option<f64> => optional_float("ratio", RATIO, "", "Ratio of input dB to output dB above threshold"),
        #[serde(rename = "attack-ms")]
        attack_ms: Option<f64> => optional_float("attack-ms", ATTACK_MS, "ms", "Attack time"),
        #[serde(rename = "release-ms")]
        release_ms: Option<f64> => optional_float("release-ms", RELEASE_MS, "ms", "Release time"),
        #[serde(rename = "makeup-db")]
        makeup_db: Option<f64> => optional_float("makeup-db", MAKEUP_DB, "dB", "Gain after compression"),
        detector: Option<DetectorSource> => param("detector", ParamType::TrackOrInternal { values: ["internal"] }, false, None, Flag("SOURCE"), "Internal signal or another track's ID"),
    } => "track insert compressor", Edit, "Edit a compressor insert", "fast-forward track insert compressor t1 i1 --threshold-db -24 --detector t2";
    TrackMove {
        track: String => TRACK,
        position: usize => param("position", Integer { min: 1, max: i64::MAX }, true, None, Positional, "Final position in the track list, counting from 1"),
    } => "track move", Edit, "Move a track and renumber track IDs", "fast-forward track move t1 2";
    TrackRemove { track: String => TRACK }
        => "track remove", Edit, "Remove a track and its notes", "fast-forward track remove t1";
    TrackRename {
        track: String => TRACK,
        name: String => param("name", Text, true, None, Positional, "New track name"),
    } => "track rename", Edit, "Rename a track", "fast-forward track rename t1 bass";
    TrackVolume {
        track: String => TRACK,
        db: f64 => param("db", Float { min: *VOLUME.start(), max: Some(*VOLUME.end()), unit: "dB" }, true, None, Positional, "Track gain in decibels"),
    } => "track volume", Edit, "Set track volume", "fast-forward track volume t1 -6";
    TrackPan {
        track: String => TRACK,
        pan: f64 => param("pan", Float { min: *PAN.start(), max: Some(*PAN.end()), unit: "" }, true, None, Positional, "Stereo position from -1 to 1"),
    } => "track pan", Edit, "Set track pan", "fast-forward track pan t1 -0.3";
    TrackInput {
        track: String => TRACK,
        #[serde(serialize_with = "serialize_input_channel")]
        channel: Option<NonZeroU16> => param("channel", ParamType::InputChannel { min: NonZeroU16::MIN.get(), max: NonZeroU16::MAX.get(), values: ["off"] }, true, None, Positional, "Input channel from 1 to 65535, or off"),
    } => "track input", Edit, "Set a track's input channel", "fast-forward track input t1 2";
    TrackMute {
        track: String => TRACK,
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; omit to toggle"),
    } => "track mute", Edit, "Set or toggle track mute", "fast-forward track mute t1";
    TrackSolo {
        track: String => TRACK,
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; omit to toggle"),
    } => "track solo", Edit, "Set or toggle track solo", "fast-forward track solo t1";
    MasterVolume {
        db: f64 => param("db", Float { min: *VOLUME.start(), max: Some(*VOLUME.end()), unit: "dB" }, true, None, Positional, "Master gain in decibels"),
    } => "master volume", Edit, "Set master volume", "fast-forward master volume -3";
    MasterLimiter {
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; with no arguments, toggle"),
        #[serde(rename = "gain-db")]
        gain_db: Option<f64> => optional_float("gain-db", LIMITER_GAIN, "dB", "Input boost while limiting is on"),
    } => "master limiter", Edit, "Set limiter state or input gain", "fast-forward master limiter on --gain-db 6";
    MasterEffectAdd {
        kind: String => text("kind", "Built-in effect kind from fast-forward blocks, or clap"),
        id: Option<String> => param("id", Text, false, None, Flag("ID"), "Built-in block ID; defaults to the first free numbered ID"),
        plugin: Option<String> => param("plugin", Text, false, None, Flag("ID"), "CLAP effect descriptor ID (required for clap only)"),
    } => "master effect add", Edit, "Append an effect before the master limiter", "fast-forward master effect add eq";
    MasterEffectBypass {
        effect: String => text("effect", "Master effect ID"),
        on: bool => param("on", OnOff, true, None, Positional, "Whether the effect is bypassed"),
    } => "master effect bypass", Edit, "Set whether a master effect is bypassed", "fast-forward master effect bypass eq1 on";
    MasterEffectMove {
        effect: String => text("effect", "Master effect ID"),
        position: usize => param("position", Integer { min: 1, max: i64::MAX }, true, None, Positional, "Final position in the chain, counting from 1"),
    } => "master effect move", Edit, "Move an effect in the master chain", "fast-forward master effect move compressor1 1";
    MasterEffectRemove {
        block: String => text("block", "Master effect ID"),
    } => "master effect remove", Edit, "Remove an effect from the master chain", "fast-forward master effect remove eq1";
    MasterEffectSet {
        parameter: String => text("parameter", "Parameter as block.param"),
        value: Value => param("value", ParamType::BlockValue, true, None, Positional, "Value from the block catalog"),
    } => "master effect set", Edit, "Set a built-in master effect parameter", "fast-forward master effect set eq1.low_gain -3";
    ReturnAdd {
        name: Option<String> => param("name", Text, false, None, Positional, "Return name; defaults to its ID"),
        effect: Option<String> => param("effect", Text, false, None, Flag("KIND"), "Initial track effect, set fully wet"),
    } => "return add", Edit, "Add a shared effect return", "fast-forward return add verb --effect reverb";
    ReturnRemove { #[serde(rename = "return")] ret: String => RETURN }
        => "return remove", Edit, "Remove a return and its sends", "fast-forward return remove r1";
    ReturnVolume {
        #[serde(rename = "return")] ret: String => RETURN,
        db: f64 => param("db", Float { min: *VOLUME.start(), max: Some(*VOLUME.end()), unit: "dB" }, true, None, Positional, "Return gain in decibels"),
    } => "return volume", Edit, "Set return volume", "fast-forward return volume r1 -6";
    ReturnPan {
        #[serde(rename = "return")] ret: String => RETURN,
        pan: f64 => param("pan", Float { min: *PAN.start(), max: Some(*PAN.end()), unit: "" }, true, None, Positional, "Stereo position from -1 to 1"),
    } => "return pan", Edit, "Set return pan", "fast-forward return pan r1 0.3";
    ReturnMute {
        #[serde(rename = "return")] ret: String => RETURN,
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; omit to toggle"),
    } => "return mute", Edit, "Set or toggle return mute", "fast-forward return mute r1";
    ReturnEffectAdd {
        #[serde(rename = "return")] ret: String => RETURN,
        kind: String => text("kind", "Built-in track effect kind from fast-forward blocks, or clap"),
        id: Option<String> => param("id", Text, false, None, Flag("ID"), "Built-in block ID; defaults to the first free numbered ID"),
        plugin: Option<String> => param("plugin", Text, false, None, Flag("ID"), "CLAP effect descriptor ID (required for clap only)"),
    } => "return effect add", Edit, "Append an effect to a return", "fast-forward return effect add r1 delay";
    ReturnEffectBypass {
        #[serde(rename = "return")] ret: String => RETURN,
        effect: String => text("effect", "Return effect ID"),
        on: bool => param("on", OnOff, true, None, Positional, "Whether the effect is bypassed"),
    } => "return effect bypass", Edit, "Set whether a return effect is bypassed", "fast-forward return effect bypass r1 reverb1 on";
    ReturnEffectMove {
        #[serde(rename = "return")] ret: String => RETURN,
        effect: String => text("effect", "Return effect ID"),
        position: usize => param("position", Integer { min: 1, max: i64::MAX }, true, None, Positional, "Final position in the chain, counting from 1"),
    } => "return effect move", Edit, "Move an effect in a return's chain", "fast-forward return effect move r1 delay1 1";
    ReturnEffectRemove {
        #[serde(rename = "return")] ret: String => RETURN,
        block: String => text("block", "Return effect ID"),
    } => "return effect remove", Edit, "Remove an effect from a return", "fast-forward return effect remove r1 reverb1";
    ReturnEffectSet {
        #[serde(rename = "return")] ret: String => RETURN,
        parameter: String => text("parameter", "Parameter as block.param"),
        value: Value => param("value", ParamType::BlockValue, true, None, Positional, "Value from the block catalog"),
    } => "return effect set", Edit, "Set a built-in return effect parameter", "fast-forward return effect set r1 reverb1.size 0.7";
    SendSet {
        track: String => TRACK,
        #[serde(rename = "return")] ret: String => RETURN,
        db: f64 => param("db", Float { min: *VOLUME.start(), max: Some(*VOLUME.end()), unit: "dB" }, true, None, Positional, "Send gain in decibels"),
    } => "send set", Edit, "Add a post-fader send or change its gain", "fast-forward send set t1 r1 -12";
    SendRemove { track: String => TRACK, #[serde(rename = "return")] ret: String => RETURN }
        => "send remove", Edit, "Remove a track's send to a return", "fast-forward send remove t1 r1";
    NoteSet {
        note: String => NOTE,
        pitch: Option<Pitch> => param("pitch", ParamType::Pitch, false, None, Flag("P"), "New pitch"),
        start: Option<Ticks> => param("start", Beats, false, None, Flag("B"), "New start in beats"),
        length: Option<Ticks> => param("length", Beats, false, None, Flag("B"), "New length in beats"),
        vel: Option<u8> => param("vel", VELOCITY_TYPE, false, None, Flag("N"), "New MIDI velocity"),
    } => "note set", Edit, "Change at least one note property", "fast-forward note set n1 --length 0.5";
    NoteQuantize {
        note: Vec<String> => param("note", NoteId, true, None, Rest, "One or more note IDs"),
        grid: Ticks => param("grid", Beats, true, None, Flag("BEATS"), "Grid spacing in beats, at least one tick"),
        amount: f64 => param("amount", Float { min: *TIMING_AMOUNT.start(), max: Some(*TIMING_AMOUNT.end()), unit: "percent" }, false, Some("100"), Flag("PERCENT"), "Percent of the way to the grid"),
    } => "note quantize", Edit, "Move note starts to the nearest grid line", "fast-forward note quantize n1 n2 --grid 0.25";
    NoteSwing {
        note: Vec<String> => param("note", NoteId, true, None, Rest, "One or more note IDs"),
        grid: Ticks => param("grid", Beats, true, None, Flag("BEATS"), "Grid spacing in beats, 1/8 or 1/16 also accepted"),
        amount: f64 => param("amount", Float { min: *TIMING_AMOUNT.start(), max: Some(*TIMING_AMOUNT.end()), unit: "percent" }, true, None, Flag("PERCENT"), "Swing amount: 0 is straight, 100 is triplet feel"),
    } => "note swing", Edit, "Delay every second grid step for a swing feel", "fast-forward note swing n1 n2 n3 --grid 0.25 --amount 60";
    NoteCopy {
        note: Vec<String> => param("note", NoteId, true, None, Rest, "One or more note IDs"),
        to: Ticks => param("to", Beats, true, None, Flag("BEATS"), "Start of the earliest copy in beats"),
        clip: Option<String> => param("clip", ClipId, false, None, Flag("CLIP"), "Destination clip; defaults to the source clip"),
    } => "note copy", Edit, "Copy notes so the earliest starts at a beat", "fast-forward note copy n1 n2 n3 --to 8";
    NoteRemove { note: Vec<String> => param("note", NoteId, true, None, Rest, "One or more note IDs") }
        => "note remove", Edit, "Remove notes by ID", "fast-forward note remove n1 n2";
    NoteClear { track: String => TRACK, from: Option<Ticks> => FROM, to: Option<Ticks> => TO }
        => "note clear", Edit, "Clear notes from a track", "fast-forward note clear t1 --from 0 --to 4";
    TrackList => "track list", Query, "List tracks and their assigned sounds in JSON", "fast-forward track list --json";
    TrackArm { track: String => TRACK }
        => "track arm", Session, "Play MIDI on this track", "fast-forward track arm t2";
    NoteList { track: String => TRACK, from: Option<Ticks> => FROM, to: Option<Ticks> => TO }
        => "note list", Query, "List notes on a track", "fast-forward note list t1 --from 0 --to 4";
    State => "state", Query, "Show the project", "fast-forward state";
    Mixer => "mixer", Query, "Show master, track and return mixer settings", "fast-forward mixer";
    Meters => "meters", Session, "Show current track, return and master peaks", "fast-forward meters --json";
    Commands => "commands", Query, "List commands and their parameters", "fast-forward commands";
    Skill { reference: Option<String> => param("reference", Text, false, None, Flag("NAME"), "Print only the named reference") }
        => "skill", Query, "Print the bundled Fast Forward skill", "fast-forward skill";
    Batch => "batch", Edit, "Apply edits from JSON lines on stdin as one step", "fast-forward batch";
    Undo => "undo", Session, "Undo the last edit", "fast-forward undo";
    Redo => "redo", Session, "Redo the last undone edit", "fast-forward redo";
    AbStart { title: Option<String> => param("title", Text, false, None, Positional, "Comparison title; required for a new comparison") }
        => "ab start", Session, "Bookmark the original mix or resume editing B", "fast-forward ab start Drums";
    AbSwitch { side: Option<AbSide> => param("side", ParamType::OneOf { values: &["a", "b"] }, false, None, Positional, "Side to hear; omit to toggle") }
        => "ab switch", Session, "Audition A or B without stopping playback", "fast-forward ab switch a";
    AbMatch { on: Option<bool> => param("on", OnOff, false, None, Positional, "Enable or disable matching; omit to toggle") }
        => "ab match", Session, "Match B's live audition loudness to A", "fast-forward ab match on";
    AbKeep => "ab keep", Session, "Keep B as one undo step", "fast-forward ab keep";
    AbDiscard => "ab discard", Session, "Discard B and restore the original mix", "fast-forward ab discard";
    AbStatus => "ab status", Session, "Show the live comparison and its active side", "fast-forward ab status --json";
    Save { file: Option<String> => param("file", ParamType::FilePath, false, None, Positional, "Project path; defaults to the current path") }
        => "save", Session, "Save the running project", "fast-forward save song.ffp";
    Open {
        file: Option<String> => param("file", ParamType::FilePath, false, None, Positional, "Project path; starts a new song with MIDI and audio tracks if omitted and no session is running"),
        discard: bool => param("discard", OnOff, false, Some("off"), Argument::Switch, "Discard unsaved edits"),
        buffer: Option<u32> => BUFFER,
        #[serde(rename = "no-audio")]
        no_audio: bool => NO_AUDIO,
        #[serde(rename = "no-midi")]
        no_midi: bool => NO_MIDI,
    } => "open", Session, "Open a project or start the window", "fast-forward open song.ffp";
    Quit { force: bool => param("force", OnOff, false, Some("off"), Argument::Switch, "Discard unsaved edits") }
        => "quit", Session, "Quit the running app", "fast-forward quit --force";
    Status => "status", Query, "Show the running project's status", "fast-forward status";
    Play => "play", Session, "Play from the current beat", "fast-forward play";
    Record => "record", Session, "Start or end a MIDI take", "fast-forward record";
    ClickOn => "click on", Session, "Enable the metronome", "fast-forward click on";
    ClickOff => "click off", Session, "Disable the metronome", "fast-forward click off";
    CountInOn => "count-in on", Session, "Count four beats before recording from stop", "fast-forward count-in on";
    CountInOff => "count-in off", Session, "Record immediately from stop", "fast-forward count-in off";
    MidiList => "midi list", Query, "List MIDI inputs and their connection status", "fast-forward midi list";
    MidiConnect { port: String => param("port", Text, true, None, Positional, "Case-insensitive part of the port name") }
        => "midi connect", Session, "Connect one MIDI input", "fast-forward midi connect UR28M";
    MidiRescan => "midi rescan", Session, "Find and connect new MIDI inputs", "fast-forward midi rescan";
    InputList => "input list", Query, "List concrete audio inputs", "fast-forward input list --json";
    InputSelect { device_id: String => param("device_id", Text, true, None, Positional, "Host-qualified input device ID") }
        => "input select", Session, "Capture from one pinned audio input", "fast-forward input select pipewire:alsa_input.usb-Mic";
    InputOff => "input off", Session, "Stop capturing audio input", "fast-forward input off";
    InputStatus => "input status", Query, "Show audio input state, track assignments and peaks", "fast-forward input status --json";
    HumEnable => "hum enable", Session, "Monitor hummed notes from the armed track's assigned input", "fast-forward hum enable";
    HumDisable => "hum disable", Session, "Stop listening for hummed notes without closing the input", "fast-forward hum disable";
    HumStatus => "hum status", Query, "Show the live hum route and dropped evidence", "fast-forward hum status --json";
    CueEnable {
        channel: NonZeroU16 => param("channel", Integer { min: 1, max: 65_535 }, false, Some("1"), Flag("N"), "1-based channel of the selected input"),
        #[serde(rename = "gain-db")]
        gain_db: Option<f64> => param("gain-db", Float { min: 0.0, max: Some(30.0), unit: "dB" }, false, Some("0"), Flag("DB"), "Detector-only gain for quiet microphones; does not change input or playback levels"),
    } => "cue enable", Session, "Mark spoken phrase onsets against playback", "fast-forward cue enable";
    CueDisable => "cue disable", Session, "Stop marking speech and forget cues", "fast-forward cue disable";
    CueList => "cue list", Query, "List speech cues and detector counts", "fast-forward cue list --json";
    Stop => "stop", Session, "Stop playback; stop again to rewind", "fast-forward stop";
    Seek { beat: Ticks => param("beat", Beats, true, None, Positional, "New position in beats") }
        => "seek", Session, "Move the playhead", "fast-forward seek 8";
    Serve {
        file: Option<String> => param("file", ParamType::FilePath, false, None, Positional, "Project path; starts a new song with MIDI and audio tracks if omitted"),
        buffer: Option<u32> => BUFFER,
        #[serde(rename = "no-audio")]
        no_audio: bool => NO_AUDIO,
        #[serde(rename = "no-midi")]
        no_midi: bool => NO_MIDI,
    } => "serve", Session, "Start a headless live session", "fast-forward serve song.ffp";
    SkillInstall => "skill install", Session, "Install the bundled Fast Forward skill", "fast-forward skill install";
    Generate {
        model: String => param("model", Text, true, None, Flag("ID"), "Model ID from generate models"),
        prompt: String => param("prompt", Text, true, None, Flag("TEXT"), "Description of one part"),
        seed: u64 => param("seed", ParamType::Seed, false, Some("0"), Flag("N"), "Unsigned 64-bit seed"),
        #[serde(rename = "negative-prompt")]
        negative_prompt: Option<String> => param("negative-prompt", Text, false, None, Flag("TEXT"), "What to avoid; used only when CFG is above 1"),
        cfg: Option<f32> => param("cfg", Float { min: 1.0, max: Some(MAX_GENERATION_CFG), unit: "" }, false, None, Flag("NUMBER"), "Guidance scale; defaults to 1"),
        bars: Option<u32> => param("bars", Integer { min: 1, max: MAX_GENERATION_BARS }, false, None, Flag("N"), "Whole 4/4 bars at the song tempo; requires a song"),
        seconds: Option<f64> => param("seconds", Float { min: 0.0, max: None, unit: "s" }, false, None, Flag("SECONDS"), "Positive duration in seconds; standalone only"),
        track: Option<String> => param("track", TrackId, false, None, Flag("T"), "Destination audio track; requires a song"),
        start: Option<Ticks> => param("start", ParamType::SongBeat, false, None, Flag("BEAT"), "Clip start in beats; requires a song"),
        out: Option<String> => param("out", ParamType::FilePath, false, None, Flag("WAV"), "New output WAV; standalone only"),
    } => "generate", Session, "Generate a local audio part as a WAV or clip", "fast-forward generate --model stable-audio-3-medium --prompt \"$PROMPT\" --seconds 8 --out take.wav";
    GenerateModels => "generate models", Query, "List local audio generation models and licenses", "fast-forward generate models";
    GenerateModelsDir {
        path: Option<String> => param("path", ParamType::FilePath, false, None, Positional, "Store models in this existing directory"),
        reset: bool => param("reset", OnOff, false, Some("off"), Argument::Switch, "Use the default cache directory again"),
    } => "generate models-dir", Session, "Show, set or reset the local audio generation models directory", "fast-forward generate models-dir";
    ImportAbleton {
        set: String => param("set", ParamType::FilePath, true, None, Positional, "Ableton Live 11 .als file"),
        out: String => param("out", ParamType::FilePath, true, None, Flag("DIR"), "Directory for the new project and conversion manifest"),
        name: Option<String> => param("name", Text, false, None, Flag("NAME"), "Output basename; defaults to the set's filename stem"),
        #[serde(rename = "project-dir")]
        project_dir: Option<String> => param("project-dir", ParamType::FilePath, false, None, Flag("DIR"), "Live project root; defaults to the set's parent directory"),
        #[serde(rename = "search-dir")]
        search_dirs: Option<Vec<String>> => param("search-dir", ParamType::FilePath, false, None, Argument::RepeatFlag("DIR"), "Additional media search root; repeat to add more"),
        #[serde(rename = "patch-map")]
        patch_map: Option<String> => param("patch-map", ParamType::FilePath, false, None, Flag("FILE"), "JSON mapping Live MIDI track IDs to local patch references"),
        #[serde(rename = "automation-map")]
        automation_map: Option<String> => param("automation-map", ParamType::FilePath, false, None, Flag("FILE"), "JSON calibration rules for native patch automation"),
    } => "import ableton", Session, "Convert a Live 11 arrangement to a new project without a session", "fast-forward import ableton set.als --out converted";
    LauncherInstall => "launcher install", Session, "Add Fast Forward to the app launcher", "fast-forward launcher install";
    LauncherRemove => "launcher remove", Session, "Remove Fast Forward from the app launcher", "fast-forward launcher remove";
    ControllerSetup { print: bool => param("print", OnOff, false, Some("off"), Argument::Switch, "Print the udev rule without installing it") }
        => "controller setup", Session, "Install the Komplete Kontrol udev rule once", "fast-forward controller setup --print";
    ControllerStatus => "controller status", Query, "Show the udev rule and access to supported Komplete Kontrol keyboards", "fast-forward controller status --json";
    ProjectNew { file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the new project") }
        => "project new", Session, "Create a project", "fast-forward project new fresh.ffp";
    Measure {
        track: Option<String> => MEASURE_TRACK,
        pad: Option<String> => MEASURE_PAD,
        #[serde(rename = "return")]
        ret: Option<String> => MEASURE_RETURN,
        from: Option<Ticks> => AUDIO_FROM,
        to: Option<Ticks> => AUDIO_TO,
        tail: Option<f64> => AUDIO_TAIL,
    } => "measure", Query, "Measure levels and brightness", "fast-forward measure --track t1";
    Spectrum {
        track: Option<String> => MEASURE_TRACK,
        pad: Option<String> => MEASURE_PAD,
        #[serde(rename = "return")]
        ret: Option<String> => MEASURE_RETURN,
        from: Option<Ticks> => AUDIO_FROM,
        to: Option<Ticks> => AUDIO_TO,
        tail: Option<f64> => AUDIO_TAIL,
    } => "spectrum", Query, "Read 1/3-octave band levels", "fast-forward spectrum --track t1 --from 0 --to 16 --json";
    Clash {
        track: String => TRACK,
        other: Option<String> => param("other", TrackId, false, None, Positional, "Other track ID; defaults to the rest of the mix"),
        from: Option<Ticks> => AUDIO_FROM,
        to: Option<Ticks> => AUDIO_TO,
    } => "clash", Query, "Find frequency ranges two tracks share", "fast-forward clash t1 t2 --json";
    Overview {
        from: Option<Ticks> => AUDIO_FROM,
        to: Option<Ticks> => AUDIO_TO,
    } => "overview", Query, "Show sections, playing tracks, levels and automation", "fast-forward overview --json";
    Render {
        file: String => param("file", ParamType::FilePath, true, None, Positional, "Path of the output WAV"),
        from: Option<Ticks> => AUDIO_FROM,
        to: Option<Ticks> => AUDIO_TO,
        tail: Option<f64> => AUDIO_TAIL,
        rate: String => param("rate", ParamType::OneOf { values: &["44100", "48000", "96000"] }, false, Some("48000"), Flag("HZ"), "Sample rate in Hz"),
        bits: String => param("bits", ParamType::OneOf { values: &["16", "24", "32f"] }, false, Some("32f"), Flag("BITS"), "WAV sample encoding"),
    } => "render", Session, "Render a stereo WAV", "fast-forward render out.wav";
    Listen {
        track: Option<String> => ParamSpec { help: "Fresh render of one track even if muted; defaults to the mix", ..MEASURE_TRACK },
        from: Option<Ticks> => ParamSpec { help: "First beat to keep; omit to use the passage default", ..AUDIO_FROM },
        to: Option<Ticks> => ParamSpec { help: "End beat before the tail; omit to use the passage default", ..AUDIO_TO },
        tail: Option<f64> => ParamSpec { ty: Float { min: 0.0, max: Some(2.0), unit: "seconds" }, ..AUDIO_TAIL },
        last: Option<f64> => param("last", Float { min: 0.0, max: Some(30.0), unit: "seconds" }, false, None, Flag("SECONDS"), "Write the live master as it played in the last SECONDS (at most 30) instead of rendering"),
        cue: Option<String> => param("cue", Text, false, None, Flag("ID|latest"), "Keep live master history around a speech cue; --last defaults to 8 seconds"),
        out: Option<String> => param("out", ParamType::FilePath, false, None, Flag("WAV"), "Keep the WAV at this path instead of using a temporary file"),
    } => "listen", Session, "Render and measure a passage to hear", "fast-forward listen --from 0 --to 4";

    AutomationSet {
        track: String => AUTOMATION_OWNER,
        target: String => AUTOMATION_TARGET,
        beat: Ticks => AUTOMATION_BEAT,
        value: f64 => param("value", ParamType::AutomationValue, true, None, Positional, "Value in the target's unit");
        param: AutomationParam
    } => "automation set", Edit, "Set a breakpoint at a song beat", "fast-forward automation set t1 volume 32 -60";
    AutomationRemove {
        track: String => AUTOMATION_OWNER,
        target: String => AUTOMATION_TARGET,
        beat: Ticks => AUTOMATION_BEAT,
    } => "automation remove", Edit, "Remove a breakpoint", "fast-forward automation remove t1 volume 32";
    AutomationClear {
        track: String => AUTOMATION_OWNER,
        target: String => AUTOMATION_TARGET,
        from: Option<Ticks> => param("from", ParamType::SongBeat, false, None, Flag("B"), "Include points at this beat or later"),
        to: Option<Ticks> => param("to", ParamType::SongBeat, false, None, Flag("B"), "Exclude points at this beat or later"),
    } => "automation clear", Edit, "Clear a lane or a range of breakpoints", "fast-forward automation clear t1 volume --from 8 --to 24";
    AutomationMove {
        track: String => AUTOMATION_OWNER,
        target: String => AUTOMATION_TARGET,
        beat: Ticks => AUTOMATION_BEAT,
        to: Option<Ticks> => param("to", ParamType::SongBeat, false, None, Flag("B"), "New song beat"),
        value: Option<f64> => param("value", ParamType::AutomationValue, false, None, Flag("V"), "New value in the target's unit"),
    } => "automation move", Edit, "Change a breakpoint's beat, value or both", "fast-forward automation move t1 volume 32 --to 24 --value -48";
    AutomationEnable {
        track: String => AUTOMATION_OWNER,
        target: String => AUTOMATION_TARGET,
        on: Option<bool> => param("on", OnOff, false, None, Positional, "On or off; omit to toggle"),
    } => "automation enable", Edit, "Set or toggle a lane without losing its breakpoints", "fast-forward automation enable t1 volume off";
    AutomationList {
        track: Option<String> => param("track", ParamType::ControlOwner, false, None, Positional, "List lanes on this mixer strip only"),
        target: Option<String> => param("target", Text, false, None, Flag("CONTROL"), "List only this control's lane (requires a mixer strip ID)"),
        at: Option<Ticks> => param("at", ParamType::SongBeat, false, None, Flag("B"), "Show each lane's value at this song beat"),
    } => "automation list", Query, "List automation lanes", "fast-forward automation list t1 --at 16";
    AutomationTargets {
        track: String => AUTOMATION_OWNER,
        all: bool => param("all", OnOff, false, Some("off"), Argument::Switch, "Include non-automatable block and CLAP controls with reasons"),
    } => "automation targets", Query, "Discover controls on a mixer strip", "fast-forward automation targets t1 --all";
}

/// Lists all commands and their documentation.
pub fn registry() -> &'static [CommandSpec] {
    SPECS
}

fn unknown_command(name: &str) -> CommandError {
    CommandError::new(
        "unknown_command",
        format!("unknown command {name:?}."),
        "Use fast-forward commands to list commands.",
    )
}

fn lookup(name: &str) -> Result<&'static CommandSpec, CommandError> {
    registry()
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| unknown_command(name))
}

#[expect(
    clippy::ref_option,
    clippy::trivially_copy_pass_by_ref,
    reason = "serde serialize_with borrows the field as declared"
)]
fn serialize_input_channel<S: Serializer>(
    channel: &Option<NonZeroU16>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match channel {
        Some(channel) => serializer.serialize_u16(channel.get()),
        None => serializer.serialize_str("off"),
    }
}

fn field<T: DeserializeOwned>(
    args: &mut Map<String, Value>,
    name: &str,
) -> Result<T, CommandError> {
    serde_json::from_value(args.remove(name).unwrap_or(Value::Null)).map_err(|error| {
        CommandError::new(
            "invalid_argument",
            format!("invalid {name}: {error}"),
            "Use fast-forward commands to check the parameter type.",
        )
    })
}

impl Command {
    /// Parses positional values and `--flag value` arguments after the command name.
    ///
    /// # Errors
    /// Returns the same argument errors as [`Self::parse_wire`].
    pub fn parse_text(name: &str, args: &[&str]) -> Result<Self, CommandError> {
        let spec = lookup(name)?;
        let mut positionals = spec.params.iter().filter(|p| p.argument == Positional);
        let rest = spec.params.iter().find(|p| p.argument == Rest);
        let mut remaining = Vec::new();
        let mut tokens = args.iter().copied();
        let mut values = Map::new();
        let mut flags = true;
        while let Some(token) = tokens.next() {
            if flags && token == "--" {
                flags = false;
            } else if let Some(flag) = flags.then(|| token.strip_prefix("--")).flatten() {
                let (key, inline) = flag
                    .split_once('=')
                    .map_or((flag, None), |(key, val)| (key, Some(val)));
                let param = spec
                    .params
                    .iter()
                    .find(|p| {
                        p.name == key
                            && matches!(
                                p.argument,
                                Flag(_) | Argument::RepeatFlag(_) | Argument::Switch
                            )
                    })
                    .ok_or_else(|| spec.arg_error(&format!("unknown flag --{key}")))?;
                let value = if param.argument == Argument::Switch {
                    if inline.is_some() {
                        return Err(spec.arg_error(&format!("--{key} takes no value")));
                    }
                    Value::Bool(true)
                } else {
                    Value::from(
                        inline
                            .or_else(|| tokens.next())
                            .ok_or_else(|| spec.arg_error(&format!("missing value for --{key}")))?,
                    )
                };
                if param.argument.is_list() {
                    values
                        .entry(param.name)
                        .or_insert_with(|| Value::Array(Vec::new()))
                        .as_array_mut()
                        .ok_or_else(|| spec.arg_error(&format!("--{key} requires a list")))?
                        .push(value);
                } else if values.insert(param.name.into(), value).is_some() {
                    return Err(spec.arg_error(&format!("duplicate flag --{key}")));
                }
            } else if let Some(param) = positionals.next() {
                values.insert(param.name.into(), Value::from(token));
            } else if rest.is_some() {
                remaining.push(Value::from(token));
            } else {
                return Err(spec.arg_error(&format!("unexpected argument {token:?}")));
            }
        }
        if let Some(param) = rest
            && !remaining.is_empty()
        {
            values.insert(param.name.into(), Value::Array(remaining));
        }
        spec.parse_args(values)
    }

    /// Parses a JSON object with `cmd` and optional `args` keys.
    ///
    /// # Errors
    /// Returns a command or argument error for invalid input.
    pub fn parse_wire(value: Value) -> Result<Self, CommandError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            cmd: String,
            #[serde(default)]
            args: Map<String, Value>,
        }
        let wire: Wire = serde_json::from_value(value).map_err(|error| {
            CommandError::new(
                "invalid_command",
                format!("invalid command: {error}"),
                "Pass a JSON object with cmd and args keys.",
            )
        })?;
        lookup(&wire.cmd)?.parse_args(wire.args)
    }
}

impl Command {
    /// Returns the history duration and optional cue for a captured, rather than rendered, listen.
    pub fn listen_history(&self) -> Option<(f64, Option<&str>)> {
        if let Self::Listen { last, cue, .. } = self {
            let seconds = last.or(cue.as_ref().map(|_| 8.0))?;
            Some((seconds, cue.as_deref()))
        } else {
            None
        }
    }

    /// Checks argument constraints on a command, including commands built directly.
    ///
    /// # Errors
    /// Returns an error if argument values or combinations are invalid.
    #[expect(
        clippy::too_many_lines,
        reason = "list every command so new variants require an explicit validation decision"
    )]
    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::TempoSet { bpm } | Self::AudioSourceTempo { bpm: Some(bpm), .. }
                if !TEMPO.contains(bpm) =>
            {
                Err(tempo_error())
            }
            Self::TrackVolume { db, .. }
            | Self::MasterVolume { db }
            | Self::ReturnVolume { db, .. }
            | Self::SendSet { db, .. } => check_volume(*db, VOLUME),
            Self::AudioGain { db, .. } => check_volume(*db, CLIP_GAIN),
            Self::AudioPitch {
                semitones, cents, ..
            } => {
                let spec = self.spec();
                if !(-12..=12).contains(semitones) || !(-99..=99).contains(cents) {
                    return Err(spec.arg_error("expected -12 to 12 semitones and -99 to 99 cents"));
                }
                if !CLIP_PITCH_CENTS.contains(&(semitones * 100 + cents)) {
                    return Err(
                        spec.arg_error("pitch must stay within one octave (-1200 to 1200 cents)")
                    );
                }
                Ok(())
            }
            Self::MasterLimiter {
                gain_db: Some(db), ..
            } if !LIMITER_GAIN.contains(db) => {
                Err(self.spec().arg_error("--gain-db must be from 0 to 18 dB"))
            }
            Self::AudioTempo {
                near: Some(bpm), ..
            } if !bpm.is_finite() || *bpm <= 0.0 => {
                Err(self.spec().arg_error("--near must be greater than zero"))
            }
            Self::AudioCompare { window, .. } if !window.is_finite() || *window <= 0.0 => {
                Err(self.spec().arg_error("--window must be greater than zero"))
            }
            Self::AudioCompare { from, .. } if !from.is_finite() || *from < 0.0 => {
                Err(self.spec().arg_error("--from must not be negative"))
            }
            Self::AudioOffset { seconds, .. } if !seconds.is_finite() || *seconds < 0.0 => {
                Err(offset_error())
            }
            Self::TrackPan { pan, .. } | Self::ReturnPan { pan, .. } if !PAN.contains(pan) => {
                Err(pan_error())
            }
            Self::ClipAdd { start, length, .. } => check_timing(Some(*start), Some(*length)),
            Self::AudioImport { start, length, .. } => check_timing(*start, *length),
            Self::ClipMove { start, .. } | Self::ClipCopy { start, .. } => {
                check_timing(Some(*start), None)
            }
            Self::ClipLength { length, .. } | Self::ClipSpan { span: length, .. } => {
                check_timing(None, Some(*length))
            }
            Self::ClipLoop { count, .. } if !CLIP_LOOPS.contains(count) => {
                Err(self.spec().arg_error(&clip_loop_count_message()))
            }
            Self::NoteAdd {
                start, length, vel, ..
            } => check_note(Some(*start), Some(*length), Some(*vel)),
            Self::PatchAudition { length, vel, .. } => check_note(None, *length, *vel),
            Self::NoteSet {
                pitch,
                start,
                length,
                vel,
                ..
            } => check_note_set(self.spec(), pitch.is_some(), *start, *length, *vel),
            Self::ClipRemove { clip } if clip.is_empty() => {
                Err(self.spec().arg_error("pass at least one clip ID"))
            }
            Self::NoteRemove { note }
            | Self::NoteQuantize { note, .. }
            | Self::NoteSwing { note, .. }
            | Self::NoteCopy { note, .. }
                if note.is_empty() =>
            {
                Err(self.spec().arg_error("pass at least one note ID"))
            }
            Self::NoteQuantize { grid, .. } | Self::NoteSwing { grid, .. }
                if *grid < Ticks::ONE =>
            {
                Err(self
                    .spec()
                    .arg_error("grid must round to at least one tick"))
            }
            Self::NoteQuantize { amount, .. }
            | Self::NoteSwing { amount, .. }
            | Self::AudioSwing { amount, .. }
                if !TIMING_AMOUNT.contains(amount) =>
            {
                Err(self
                    .spec()
                    .arg_error("amount must be from 0 to 100 percent"))
            }
            Self::LoopSet { start, end } if *start < Ticks::ZERO || end <= start => Err(self
                .spec()
                .arg_error("end must be after start, and start must not be negative")),
            Self::Seek { beat } if *beat < Ticks::ZERO => {
                Err(self.spec().arg_error("beat must not be negative"))
            }
            Self::Measure {
                track: Some(_),
                ret: Some(_),
                ..
            }
            | Self::Spectrum {
                track: Some(_),
                ret: Some(_),
                ..
            } => Err(CommandError::new(
                "cli_error",
                "--track and --return cannot be used together.",
                "Pass only one scope, or omit both to measure the mix.",
            )),
            Self::Measure {
                track: None,
                pad: Some(_),
                ..
            }
            | Self::Spectrum {
                track: None,
                pad: Some(_),
                ..
            } => Err(CommandError::new(
                "cli_error",
                "--pad requires --track.",
                "Pass the ID of a track with a kit assigned.",
            )),
            Self::Clash {
                track,
                other: Some(other),
                ..
            } if track == other => Err(self
                .spec()
                .arg_error("track and other must be different tracks")),
            Self::Listen {
                last: Some(last), ..
            } if !(*last > 0.0 && *last <= 30.0) => Err(invalid_last()),
            Self::Listen {
                last,
                cue,
                track,
                from,
                to,
                tail,
                ..
            } if (last.is_some() || cue.is_some())
                && (track.is_some() || from.is_some() || to.is_some() || tail.is_some()) =>
            {
                Err(CommandError::new(
                    "listen_history_master_only",
                    "History holds only the master as it played.",
                    "For one track, run fast-forward listen --track ID --from BEAT --to BEAT; that is a fresh render, not history.",
                ))
            }
            Self::NoteClear { from, to, .. }
            | Self::NoteList { from, to, .. }
            | Self::Render { from, to, .. }
            | Self::Listen { from, to, .. }
            | Self::Measure { from, to, .. }
            | Self::Spectrum { from, to, .. }
            | Self::Clash { from, to, .. }
            | Self::Overview { from, to } => check_range(*from, *to),
            Self::TrackAdd { audio, patch, .. } => check_track_add(*audio, patch.is_some()),
            Self::AutomationSet { beat, .. } | Self::AutomationRemove { beat, .. } => {
                check_song_beats(Some(*beat))
            }
            Self::AutomationClear { from, to, .. } => {
                check_song_beats([*from, *to].into_iter().flatten())
            }
            Self::AutomationMove {
                beat, to, value, ..
            } => {
                check_song_beats(std::iter::once(*beat).chain(*to))?;
                if to.is_none() && value.is_none() {
                    return Err(self.spec().arg_error("pass --to, --value or both"));
                }
                Ok(())
            }
            Self::AutomationList { at, .. } => check_song_beats(*at),
            Self::InsertAdd { kind, plugin, .. } => match (kind, plugin) {
                (InsertKind::Clap, None) => Err(CommandError::new(
                    "missing_plugin",
                    "A CLAP insert requires --plugin.",
                    "Use fast-forward plugin list --kind effect to find the effect ID.",
                )),
                (InsertKind::Eq | InsertKind::Compressor, Some(_)) => Err(CommandError::new(
                    "unexpected_plugin",
                    "Only CLAP inserts accept --plugin.",
                    "Omit --plugin when adding an EQ or compressor.",
                )),
                (InsertKind::Clap, Some(_)) | (InsertKind::Eq | InsertKind::Compressor, None) => {
                    Ok(())
                }
            },
            Self::ReturnEffectAdd {
                kind, id, plugin, ..
            }
            | Self::MasterEffectAdd { kind, id, plugin } => match (kind.as_str(), id, plugin) {
                ("clap", Some(_), _) => Err(CommandError::new(
                    "clap_effect_id",
                    "CLAP bus effects cannot take --id.",
                    "Omit --id; CLAP effects get a project-wide insert ID.",
                )),
                ("clap", None, None) => Err(CommandError::new(
                    "missing_plugin",
                    "A CLAP bus effect requires --plugin.",
                    "Use fast-forward plugin list --kind effect to find the effect ID.",
                )),
                ("clap", None, Some(_)) | (_, _, None) => Ok(()),
                (_, _, Some(_)) => Err(CommandError::new(
                    "unexpected_plugin",
                    "Only CLAP bus effects accept --plugin.",
                    "Omit --plugin when adding a built-in effect.",
                )),
            },
            Self::InsertEq { band, .. } if !(1..=EQ_BAND_COUNT).contains(band) => Err(self
                .spec()
                .arg_error(&format!("band must be from 1 to {EQ_BAND_COUNT}"))),
            Self::GenerateModelsDir {
                path: Some(_),
                reset: true,
            } => Err(self.spec().arg_error("pass a path or --reset, not both")),
            Self::AudioFade {
                fade_in: None,
                fade_out: None,
                curve: None,
                ..
            } => Err(self.spec().arg_error("pass --in, --out or --curve")),
            Self::InsertEq {
                shape: None,
                frequency_hz: None,
                gain_db: None,
                q: None,
                slope_db: None,
                ..
            }
            | Self::InsertCompressor {
                threshold_db: None,
                ratio: None,
                attack_ms: None,
                release_ms: None,
                makeup_db: None,
                detector: None,
                ..
            } => Err(self.spec().arg_error("pass at least one setting")),
            Self::AutomationEnable { .. }
            | Self::AutomationTargets { .. }
            | Self::TrackPatch { .. }
            | Self::TrackPlugin { .. }
            | Self::PatchNew { .. }
            | Self::PatchImport { .. }
            | Self::PatchExport { .. }
            | Self::PatchRemove { .. }
            | Self::PatchRename { .. }
            | Self::BlockAdd { .. }
            | Self::BlockRemove { .. }
            | Self::BlockSet { .. }
            | Self::SampleSet { .. }
            | Self::CableAdd { .. }
            | Self::CableRemove { .. }
            | Self::Blocks
            | Self::AudioInfo { .. }
            | Self::AudioMeasure { .. }
            | Self::AudioTempo { .. }
            | Self::AudioScale { .. }
            | Self::AudioFundamental { .. }
            | Self::AudioCompare { .. }
            | Self::AudioBuffer { .. }
            | Self::AudioOffset { .. }
            | Self::AudioFade { .. }
            | Self::AudioCrossfade { .. }
            | Self::AudioList
            | Self::PatchList { .. }
            | Self::PatchShow { .. }
            | Self::PluginList { .. }
            | Self::PluginParamList { .. }
            | Self::PluginParamGet { .. }
            | Self::PluginParamSet { .. }
            | Self::PluginPresetList { .. }
            | Self::PluginPresetLoad { .. }
            | Self::PluginPresetFolderSet { .. }
            | Self::PluginPresetFolderRemove { .. }
            | Self::PluginPresetFolderList
            | Self::PluginInfo { .. }
            | Self::PluginShow { .. }
            | Self::KitNew { .. }
            | Self::KitList
            | Self::KitShow { .. }
            | Self::KitImport { .. }
            | Self::KitExport { .. }
            | Self::KitAudition { .. }
            | Self::KitRename { .. }
            | Self::KitRemove { .. }
            | Self::KitPadSet { .. }
            | Self::KitPadRemove { .. }
            | Self::InsertList { .. }
            | Self::InsertMove { .. }
            | Self::InsertRemove { .. }
            | Self::InsertBypass { .. }
            | Self::InsertEq { .. }
            | Self::InsertCompressor { .. }
            | Self::TrackMove { .. }
            | Self::TrackRemove { .. }
            | Self::TrackRename { .. }
            | Self::TrackMute { .. }
            | Self::TrackSolo { .. }
            | Self::MasterLimiter { .. }
            | Self::LoopOn
            | Self::LoopOff
            | Self::LoopSet { .. }
            | Self::TrackPan { .. }
            | Self::TrackInput { .. }
            | Self::ReturnAdd { .. }
            | Self::ReturnRemove { .. }
            | Self::ReturnPan { .. }
            | Self::ReturnMute { .. }
            | Self::MasterEffectBypass { .. }
            | Self::MasterEffectMove { .. }
            | Self::MasterEffectRemove { .. }
            | Self::MasterEffectSet { .. }
            | Self::ReturnEffectBypass { .. }
            | Self::ReturnEffectMove { .. }
            | Self::ReturnEffectRemove { .. }
            | Self::ReturnEffectSet { .. }
            | Self::SendRemove { .. }
            | Self::AudioSourceTempo { .. }
            | Self::AudioSwing { .. }
            | Self::TempoSet { .. }
            | Self::ScaleSet { .. }
            | Self::ScaleClear
            | Self::ScaleCheck { .. }
            | Self::ScaleDetect { .. }
            | Self::TuneDetect { .. }
            | Self::TuneSet { .. }
            | Self::ScaleReport
            | Self::ScaleMatch { .. }
            | Self::ScaleFix { .. }
            | Self::NoteRemove { .. }
            | Self::NoteQuantize { .. }
            | Self::NoteSwing { .. }
            | Self::NoteCopy { .. }
            | Self::ClipRemove { .. }
            | Self::ClipList { .. }
            | Self::ClipLoop { .. }
            | Self::ClipMute { .. }
            | Self::ClipSplit { .. }
            | Self::TrackList
            | Self::TrackArm { .. }
            | Self::State
            | Self::Mixer
            | Self::Meters
            | Self::Commands
            | Self::Skill { .. }
            | Self::SkillInstall
            | Self::Batch
            | Self::Undo
            | Self::Redo
            | Self::AbStart { .. }
            | Self::AbSwitch { .. }
            | Self::AbMatch { .. }
            | Self::AbKeep
            | Self::AbDiscard
            | Self::AbStatus
            | Self::Save { .. }
            | Self::Open { .. }
            | Self::Quit { .. }
            | Self::Status
            | Self::Play
            | Self::Record
            | Self::ClickOn
            | Self::ClickOff
            | Self::CountInOn
            | Self::CountInOff
            | Self::MidiList
            | Self::MidiConnect { .. }
            | Self::MidiRescan
            | Self::InputList
            | Self::InputSelect { .. }
            | Self::InputOff
            | Self::InputStatus
            | Self::HumEnable
            | Self::HumDisable
            | Self::HumStatus
            | Self::CueEnable { .. }
            | Self::CueDisable
            | Self::CueList
            | Self::Stop
            | Self::Seek { .. }
            | Self::Serve { .. }
            | Self::Generate { .. }
            | Self::GenerateModels
            | Self::GenerateModelsDir { .. }
            | Self::ImportAbleton { .. }
            | Self::LauncherInstall
            | Self::LauncherRemove
            | Self::ControllerSetup { .. }
            | Self::ControllerStatus
            | Self::ProjectNew { .. } => Ok(()),
        }
    }
}

fn check_song_beats(beats: impl IntoIterator<Item = Ticks>) -> Result<(), CommandError> {
    if beats.into_iter().any(|beat| beat < Ticks::ZERO) {
        Err(song_beat_error("must not be negative"))
    } else {
        Ok(())
    }
}

fn song_beat_error(detail: &str) -> CommandError {
    CommandError::new(
        "invalid_beat",
        format!("invalid song beat: {detail}."),
        "Pass a song beat at zero or later.",
    )
}

fn check_note_set(
    spec: &CommandSpec,
    has_pitch: bool,
    start: Option<Ticks>,
    length: Option<Ticks>,
    vel: Option<u8>,
) -> Result<(), CommandError> {
    if !has_pitch && start.is_none() && length.is_none() && vel.is_none() {
        return Err(spec.arg_error("pass at least one of --pitch, --start, --length or --vel"));
    }
    check_note(start, length, vel)
}

fn check_track_add(audio: bool, has_patch: bool) -> Result<(), CommandError> {
    if audio && has_patch {
        return Err(CommandError::new(
            "invalid_command",
            "an audio track has no patch.",
            "Leave out --patch when adding an audio track.",
        ));
    }
    Ok(())
}

pub(crate) fn id_number(id: &str, prefix: char) -> Option<u64> {
    let digits = id.strip_prefix(prefix)?;
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn check_range(from: Option<Ticks>, to: Option<Ticks>) -> Result<(), CommandError> {
    let start = from.unwrap_or(Ticks::ZERO);
    if start < Ticks::ZERO || to.is_some_and(|end| end <= start) {
        return Err(CommandError::new(
            "invalid_range",
            "to must be after from, and from must not be negative.",
            "Pass a nonnegative beat range.",
        ));
    }
    Ok(())
}

fn check_note(
    start: Option<Ticks>,
    length: Option<Ticks>,
    vel: Option<u8>,
) -> Result<(), CommandError> {
    check_timing(start, length)?;
    if vel.is_some_and(|n| !VELOCITY.contains(&n)) {
        return Err(velocity_error());
    }
    Ok(())
}

fn check_timing(start: Option<Ticks>, length: Option<Ticks>) -> Result<(), CommandError> {
    if start.is_some_and(|n| n < Ticks::ZERO) {
        return Err(CommandError::new(
            "invalid_start",
            "start must not be negative.",
            "Pass a start at beat zero or later.",
        ));
    }
    if length.is_some_and(|n| n <= Ticks::ZERO) {
        return Err(CommandError::new(
            "invalid_length",
            "length must be positive.",
            "Pass a length of at least one tick.",
        ));
    }
    Ok(())
}

fn clip_loop_count_message() -> String {
    format!(
        "count must be from {} to {}",
        CLIP_LOOPS.start(),
        CLIP_LOOPS.end()
    )
}

fn tempo_error() -> CommandError {
    CommandError::new(
        "invalid_tempo",
        "tempo must be from 20 to 400 BPM.",
        "Pass a BPM in that range.",
    )
}

fn check_volume(db: f64, range: std::ops::RangeInclusive<f64>) -> Result<(), CommandError> {
    if range.contains(&db) {
        Ok(())
    } else {
        Err(volume_error(*range.start(), *range.end()))
    }
}

fn volume_error(min: f64, max: f64) -> CommandError {
    CommandError::new(
        "invalid_volume",
        format!("volume must be between {min} and {max} dB"),
        "Pass a gain in that range.",
    )
}

fn invalid_last() -> CommandError {
    CommandError::new(
        "invalid_last",
        "--last must be more than 0 and at most 30 seconds.",
        "Pass a duration in seconds, for example --last 5.",
    )
}

fn offset_error() -> CommandError {
    CommandError::new(
        "invalid_offset",
        "offset must be a nonnegative number of seconds.",
        "Pass an offset from zero to just before the end of the file.",
    )
}

fn pan_error() -> CommandError {
    CommandError::new(
        "invalid_pan",
        "pan must be from -1 to 1",
        "Use -1 for hard left, 0 for centre, 1 for hard right.",
    )
}

fn velocity_error() -> CommandError {
    CommandError::new(
        "invalid_velocity",
        "velocity must be from 1 to 127.",
        "Pass --vel with a value in that range.",
    )
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse_wire(Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl CommandSpec {
    /// Parses named arguments from an adapter such as the CLI.
    ///
    /// # Errors
    /// Returns a parameter error when an argument does not match the spec.
    pub fn parse_args(&self, mut args: Map<String, Value>) -> Result<Command, CommandError> {
        if matches!(
            self.name,
            "plugin show"
                | "plugin param list"
                | "plugin param get"
                | "plugin param set"
                | "plugin preset list"
                | "plugin preset load"
        ) && !args.contains_key("target")
            && let Some(track) = args.remove("track")
        {
            args.insert("target".into(), track);
        }
        let mut values = Map::new();
        for param in self.params {
            let input = args
                .remove(param.name)
                .filter(|v| !v.is_null())
                .or_else(|| param.default.map(Value::from));
            if let Some(mut input) = input {
                if self.name == "note swing" && param.name == "grid" {
                    for grid in [SwingGrid::Eighth, SwingGrid::Sixteenth] {
                        if input.as_str() == Some(grid.name()) {
                            input = Value::from(grid.step().beats());
                            break;
                        }
                    }
                }
                values.insert(param.name.into(), param.parse(input)?);
            } else if param.required {
                return Err(self.arg_error(&format!("missing {}", param.name)));
            }
        }
        if let Some(key) = args.keys().next() {
            return Err(self.arg_error(&format!("unknown argument {key:?}")));
        }
        let cmd = build(self, values)?;
        cmd.validate()?;
        Ok(cmd)
    }

    fn arg_error(&self, message: &str) -> CommandError {
        CommandError::new(
            "invalid_argument",
            format!("{}: {message}.", self.name),
            "Use fast-forward commands to check the arguments.",
        )
    }
}

impl ParamSpec {
    fn parse(&self, input: Value) -> Result<Value, CommandError> {
        if self.argument.is_list() {
            if let Value::Array(items) = input
                && (!items.is_empty() || !self.required)
            {
                return items.into_iter().map(|item| self.scalar(item)).collect();
            }
            return Err(self.invalid("expected a nonempty list"));
        }
        self.scalar(input)
    }

    fn plugin_target(&self, text: &str) -> Result<(), CommandError> {
        crate::patch::check_name("plugin target ID", text)
            .map_err(|error| self.invalid(error.message()))
    }

    fn control_owner(&self, text: &str) -> Result<(), CommandError> {
        let strip = ['t', 'r']
            .into_iter()
            .any(|prefix| id_number(text, prefix).is_some());
        (text == "master" || strip)
            .then_some(())
            .ok_or_else(|| self.invalid("expected tN, rN or master"))
    }

    fn scalar(&self, input: Value) -> Result<Value, CommandError> {
        let text = match &input {
            Value::String(text) => text.as_str(),
            Value::Number(_)
                if matches!(
                    self.ty,
                    ParamType::Pitch
                        | Beats
                        | ParamType::SongBeat
                        | ParamType::AutomationValue
                        | Float { .. }
                        | Integer { .. }
                        | ParamType::Seed
                        | ParamType::InputChannel { .. }
                        | ParamType::OneOf { .. }
                        | ParamType::ClapValue
                ) =>
            {
                return self.scalar(Value::String(input.to_string()));
            }
            Value::Bool(_) if matches!(self.ty, OnOff) => return Ok(input),
            Value::Number(_) if matches!(self.ty, ParamType::BlockValue) => return Ok(input),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::Array(_)
            | Value::Object(_) => {
                return Err(self.invalid("unexpected value type"));
            }
        };
        match self.ty {
            TrackId => self.id(input, 't'),
            ParamType::ControlOwner => self.control_owner(text).map(|()| input),
            ParamType::InsertId => self.id(input, 'i'),
            ParamType::PluginTarget => self.plugin_target(text).map(|()| input),
            ParamType::TrackOrClip => self.track_or_clip(input),
            ParamType::TrackOrInternal { values } if !values.contains(&text) => self.id(input, 't'),
            NoteId => self.id(input, 'n'),
            ClipId => self.id(input, 'c'),
            ParamType::ReturnId => self.id(input, 'r'),
            ParamType::Pitch => text
                .parse::<Pitch>()
                .map(|pitch| Value::from(pitch.midi()))
                .map_err(|error| {
                    CommandError::new(
                        "invalid_pitch",
                        format!("invalid pitch {text:?}: {error}"),
                        "Pass a note name or MIDI pitch.",
                    )
                }),
            Beats => {
                let time = text
                    .parse::<Ticks>()
                    .map_err(|error| self.invalid(&error.to_string()))?;
                Ok(Value::from(time.beats()))
            }
            ParamType::SongBeat => self.song_beat(text),
            ParamType::AutomationValue => text
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .ok_or_else(|| self.invalid("expected a finite decimal")),
            Float { min, max, unit } => self.float(text, min, max, unit),
            Integer { min, max } => text
                .parse::<i64>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .map(Value::from)
                .ok_or_else(|| self.invalid(&format!("expected an integer from {min} to {max}"))),
            ParamType::Seed => text
                .parse::<u64>()
                .map(Value::from)
                .map_err(|_parse| self.invalid("expected an unsigned 64-bit integer")),
            ParamType::InputChannel { min, max, values } => {
                if values.contains(&text) {
                    return Ok(Value::Null);
                }
                text.parse::<u16>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .map(Value::from)
                    .ok_or_else(|| {
                        self.invalid(&format!("expected an integer from {min} to {max} or off"))
                    })
            }
            OnOff => match text {
                "on" => Ok(Value::Bool(true)),
                "off" => Ok(Value::Bool(false)),
                _ => Err(self.invalid("expected on or off")),
            },
            ParamType::OneOf { values } if !values.contains(&text) => {
                Err(self.invalid(&format!("expected one of {}", values.join(", "))))
            }
            ParamType::OneOf { .. }
            | ParamType::TrackOrInternal { .. }
            | Text
            | ParamType::FilePath
            | ParamType::BlockValue
            | ParamType::ClapValue => Ok(input),
        }
    }

    fn song_beat(&self, text: &str) -> Result<Value, CommandError> {
        let beat = text
            .parse::<f64>()
            .map_err(|_parse| self.invalid("expected a number"))?;
        if beat < 0.0 {
            return Err(self.invalid("must not be negative"));
        }
        let time = Ticks::try_from(beat).map_err(|error| self.invalid(&error.to_string()))?;
        Ok(Value::from(time.beats()))
    }

    fn float(
        &self,
        text: &str,
        min: f64,
        max: Option<f64>,
        unit: &str,
    ) -> Result<Value, CommandError> {
        text.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= min && max.is_none_or(|limit| *n <= limit))
            .map(Value::from)
            .ok_or_else(|| {
                self.invalid(&max.map_or_else(
                    || format!("expected at least {min} {unit}"),
                    |max| format!("must be between {min} and {max} {unit}"),
                ))
            })
    }

    fn track_or_clip(&self, input: Value) -> Result<Value, CommandError> {
        match input.as_str().and_then(|text| text.chars().next()) {
            Some(prefix @ ('t' | 'c')) => self.id(input, prefix),
            _ => Err(self.invalid("expected a track or clip ID such as t1 or c1")),
        }
    }

    fn id(&self, input: Value, prefix: char) -> Result<Value, CommandError> {
        if input
            .as_str()
            .and_then(|text| id_number(text, prefix))
            .is_some()
        {
            Ok(input)
        } else {
            Err(self.invalid(&format!("expected an ID such as {prefix}1")))
        }
    }

    fn invalid(&self, detail: &str) -> CommandError {
        let (code, message, hint) = match self.name {
            "db" if let Float {
                min,
                max: Some(max),
                ..
            } = self.ty =>
            {
                return volume_error(min, max);
            }
            _ if matches!(self.ty, ParamType::AutomationValue) => (
                "invalid_value",
                format!("invalid automation value: {detail}."),
                "Pass a finite number in the target's unit.",
            ),
            _ if matches!(self.ty, ParamType::SongBeat) => return song_beat_error(detail),
            "seconds" => return offset_error(),
            "last" => return invalid_last(),
            "pan" => return pan_error(),
            "bpm" => return tempo_error(),
            "start" if matches!(self.ty, Beats) => (
                "invalid_start",
                format!("invalid start: {detail}."),
                "Pass a start at beat zero or later.",
            ),
            "length" => (
                "invalid_length",
                format!("invalid length: {detail}."),
                "Pass a length of at least one tick.",
            ),
            "vel" => return velocity_error(),
            _ => (
                "invalid_argument",
                format!("invalid {}: {detail}.", self.name),
                "Use fast-forward commands to check the parameter type.",
            ),
        };
        CommandError::new(code, message, hint)
    }
}
