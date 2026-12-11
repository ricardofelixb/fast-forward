use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A voice or track block available in a patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    /// Pitched oscillator.
    Osc,
    /// White noise.
    Noise,
    /// State-variable filter.
    Filter,
    /// Note-gated envelope.
    Env,
    /// Low-frequency oscillator.
    Lfo,
    /// Voltage-controlled amplifier.
    Amp,
    /// Soft saturation.
    Drive,
    /// Feedback echo.
    Delay,
    /// Damped room reflections.
    Reverb,
    /// One-shot playback of a recording.
    Sampler,
    /// Stereo modulation of short delay taps.
    Chorus,
    /// Three-band equalizer for a mixer bus.
    Eq,
    /// Stereo-linked compressor for a mixer bus.
    Compressor,
}

/// The catalog entry for one block.
#[derive(Debug, Serialize)]
pub struct BlockSpec {
    /// Identifier used in commands and files.
    pub name: &'static str,
    /// The corresponding block kind.
    pub kind: BlockKind,
    /// Processing scope.
    pub scope: &'static str,
    /// Input port names.
    pub inputs: &'static [&'static str],
    /// Output port names.
    pub outputs: &'static [&'static str],
    /// Editable parameters and modulation-only ports.
    pub params: &'static [BlockParam],
}

/// Parameter metadata shared by validation, discovery and compilation.
#[derive(Debug, Serialize)]
pub struct BlockParam {
    /// Name used in commands and files.
    pub name: &'static str,
    /// Unit of the edited value, or empty for unitless values.
    pub unit: &'static str,
    /// Permitted values and default.
    #[serde(flatten)]
    pub ty: BlockParamType,
    /// Modulation metadata, if this port accepts a cable.
    pub modulation: Option<Modulation>,
}

/// How a modulation amount is interpreted.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Modulation {
    /// Unit per unit of source signal, or empty for a unitless change.
    pub unit: &'static str,
}

/// The editable values for a port.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockParamType {
    /// A continuous value.
    Float {
        /// Default value.
        default: f64,
        /// Inclusive lower bound.
        min: f64,
        /// Inclusive upper bound.
        max: f64,
    },
    /// A discrete numeric value.
    Integer {
        /// Default value.
        default: i32,
        /// Inclusive lower bound.
        min: i32,
        /// Inclusive upper bound.
        max: i32,
    },
    /// A named value.
    Choice {
        /// Default value.
        default: &'static str,
        /// Available values.
        values: &'static [&'static str],
    },
    /// A sample reference.
    Sample {
        /// The default reference, empty for silence.
        default: &'static str,
    },
    /// A port with no editable base value.
    Modulation,
}

impl BlockParamType {
    /// Returns the editable default, if any.
    pub fn default_value(self) -> Option<Value> {
        match self {
            Self::Float { default, .. } => Some(Value::from(default)),
            Self::Integer { default, .. } => Some(Value::from(default)),
            Self::Choice { default, .. } | Self::Sample { default } => Some(Value::from(default)),
            Self::Modulation => None,
        }
    }
}

/// The source that supplies normalized MIDI velocity.
pub const NOTE_VELOCITY: &str = "note.vel";
/// The sink that produces the voice signal.
pub const VOICE_OUTPUT: &str = "out.in";
/// Names of the embedded factory samples.
pub const FACTORY_SAMPLES: &[&str] = &[];

const fn spec(
    kind: BlockKind,
    name: &'static str,
    inputs: &'static [&'static str],
    params: &'static [BlockParam],
) -> BlockSpec {
    BlockSpec {
        kind,
        name,
        scope: "voice",
        inputs,
        outputs: &["out"],
        params,
    }
}

const fn effect(kind: BlockKind, name: &'static str, params: &'static [BlockParam]) -> BlockSpec {
    BlockSpec {
        scope: "track",
        ..spec(kind, name, &["in"], params)
    }
}

const fn number(
    name: &'static str,
    unit: &'static str,
    default: f64,
    min: f64,
    max: f64,
    modulation: Option<&'static str>,
) -> BlockParam {
    BlockParam {
        name,
        unit,
        ty: BlockParamType::Float { default, min, max },
        modulation: match modulation {
            Some(unit) => Some(Modulation { unit }),
            None => None,
        },
    }
}

const fn integer(
    name: &'static str,
    unit: &'static str,
    default: i32,
    min: i32,
    max: i32,
) -> BlockParam {
    BlockParam {
        name,
        unit,
        ty: BlockParamType::Integer { default, min, max },
        modulation: None,
    }
}

const fn choice(name: &'static str, values: &'static [&'static str]) -> BlockParam {
    BlockParam {
        name,
        unit: "",
        ty: BlockParamType::Choice {
            default: values[0],
            values,
        },
        modulation: None,
    }
}

static CATALOG: [BlockSpec; 13] = [
    spec(
        BlockKind::Osc,
        "osc",
        &[],
        &[
            choice("wave", &["saw", "sine", "square", "triangle"]),
            integer("octave", "octaves", 0, -3, 3),
            integer("semi", "semitones", 0, -12, 12),
            number("detune", "ct", 0.0, -100.0, 100.0, None),
            integer("unison", "voices", 1, 1, 7),
            number("spread", "ct", 20.0, 0.0, 100.0, None),
            number("level", "", 1.0, 0.0, 1.0, Some("")),
            BlockParam {
                name: "pitch",
                unit: "",
                ty: BlockParamType::Modulation,
                modulation: Some(Modulation { unit: "semitones" }),
            },
        ],
    ),
    spec(
        BlockKind::Noise,
        "noise",
        &[],
        &[number("level", "", 1.0, 0.0, 1.0, Some(""))],
    ),
    spec(
        BlockKind::Filter,
        "filter",
        &["in"],
        &[
            choice("mode", &["lowpass", "highpass", "bandpass"]),
            number("cutoff", "Hz", 2000.0, 20.0, 20_000.0, Some("semitones")),
            number("resonance", "", 0.1, 0.0, 1.0, Some("")),
            number("keytrack", "", 0.0, 0.0, 1.0, None),
        ],
    ),
    spec(
        BlockKind::Env,
        "env",
        &[],
        &[
            number("attack", "s", 0.005, 0.001, 10.0, None),
            number("decay", "s", 0.1, 0.001, 10.0, None),
            number("sustain", "", 0.7, 0.0, 1.0, None),
            number("release", "s", 0.15, 0.001, 20.0, None),
            number("velocity", "", 1.0, 0.0, 1.0, None),
        ],
    ),
    spec(
        BlockKind::Lfo,
        "lfo",
        &[],
        &[
            choice("shape", &["sine", "triangle", "square", "saw"]),
            number("rate", "Hz", 5.0, 0.01, 40.0, Some("Hz")),
        ],
    ),
    spec(
        BlockKind::Amp,
        "amp",
        &["in", "cv"],
        &[number("gain", "", 1.0, 0.0, 2.0, Some(""))],
    ),
    effect(
        BlockKind::Drive,
        "drive",
        &[
            number("amount", "", 0.3, 0.0, 1.0, None),
            number("mix", "", 1.0, 0.0, 1.0, None),
        ],
    ),
    effect(
        BlockKind::Delay,
        "delay",
        &[
            number("time", "s", 0.3, 0.01, 2.0, None),
            number("feedback", "", 0.35, 0.0, 0.95, None),
            number("mix", "", 0.25, 0.0, 1.0, None),
            number("spread", "", 0.0, 0.0, 1.0, None),
        ],
    ),
    effect(
        BlockKind::Reverb,
        "reverb",
        &[
            number("size", "", 0.5, 0.0, 1.0, None),
            number("damp", "", 0.5, 0.0, 1.0, None),
            number("mix", "", 0.25, 0.0, 1.0, None),
        ],
    ),
    spec(
        BlockKind::Sampler,
        "sampler",
        &[],
        &[
            BlockParam {
                name: "sample",
                unit: "",
                ty: BlockParamType::Sample { default: "" },
                modulation: None,
            },
            choice("mode", &["pitched", "drum"]),
            integer("key", "", 60, 0, 127),
        ],
    ),
    effect(
        BlockKind::Chorus,
        "chorus",
        &[
            number("rate", "Hz", 0.8, 0.05, 5.0, None),
            number("depth", "ms", 4.0, 0.0, 8.0, None),
            number("mix", "", 0.4, 0.0, 1.0, None),
        ],
    ),
    BlockSpec {
        scope: "bus",
        ..effect(
            BlockKind::Eq,
            "eq",
            &[
                number("low_gain", "dB", 0.0, -24.0, 24.0, None),
                number("mid_gain", "dB", 0.0, -24.0, 24.0, None),
                number("high_gain", "dB", 0.0, -24.0, 24.0, None),
            ],
        )
    },
    BlockSpec {
        scope: "bus",
        ..effect(
            BlockKind::Compressor,
            "compressor",
            &[
                number("threshold", "dBFS", -18.0, -60.0, 0.0, None),
                number("ratio", ":1", 4.0, 1.0, 20.0, None),
                number("attack", "ms", 10.0, 0.1, 200.0, None),
                number("release", "ms", 100.0, 5.0, 2000.0, None),
                number("makeup", "dB", 0.0, 0.0, 24.0, None),
            ],
        )
    },
];

/// Lists the blocks in deterministic catalog order.
pub fn block_catalog() -> &'static [BlockSpec] {
    &CATALOG
}

impl BlockKind {
    /// Returns this kind's catalog entry.
    pub fn spec(self) -> &'static BlockSpec {
        &CATALOG[self as usize]
    }
}
