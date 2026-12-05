#![warn(clippy::wildcard_enum_match_arm)]

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{CommandError, Pitch, Ticks};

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
    /// Returns the group and leaf name. Ungrouped commands have an empty group.
    pub fn parts(&self) -> (&str, &str) {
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
    /// All remaining positional values; an array on the wire.
    Rest,
}

/// Scalar values understood by the registry.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ParamType {
    /// A track identifier such as t1.
    TrackId,
    /// A project-wide note identifier such as n1.
    NoteId,
    /// A note name or MIDI pitch.
    Pitch,
    /// A decimal count of quarter notes.
    Beats,
    /// A finite decimal with inclusive bounds and a unit.
    Float {
        /// Lower bound.
        min: f64,
        /// Upper bound, if any.
        max: Option<f64>,
        /// Display unit.
        unit: &'static str,
    },
    /// A whole number with inclusive bounds.
    Integer {
        /// Lower bound.
        min: i64,
        /// Upper bound.
        max: i64,
    },
    /// An on/off switch.
    OnOff,
    /// Free text.
    Text,
    /// One of the given strings.
    OneOf {
        /// Accepted strings.
        values: &'static [&'static str],
    },
    /// A file path.
    FilePath,
}

macro_rules! commands {
    ($($variant:ident $({$($field:ident: $ty:ty => $param:expr),+ $(,)?})?
        => $name:literal, $kind:ident, $summary:literal, $example:literal;)*) => {
        /// An operation described by the registry.
        #[derive(Debug, PartialEq, Serialize)]
        #[serde(tag = "cmd", content = "args")]
        pub enum Command {
            $(#[doc = $summary] #[serde(rename = $name)] $variant $({
                $(#[doc = concat!("The `", stringify!($field), "` parameter.")] $field: $ty),+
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
                $($name => Command::$variant $({$($field: field(&mut args, stringify!($field))?),+})?,)*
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

use Argument::{Flag, Positional};
use ParamType::{Beats, Float, Integer, Text, TrackId};

commands! {
    TrackAdd { name: Option<String> => param("name", Text, false, None, Positional, "Track name; defaults to its ID") }
        => "track add", Edit, "Add a track", "ff track add lead";
    NoteAdd {
        track: String => param("track", TrackId, true, None, Positional, "Track ID"),
        pitch: Pitch => param("pitch", ParamType::Pitch, true, None, Positional, "Note name or MIDI pitch"),
        start: Ticks => param("start", Beats, true, None, Positional, "Start in beats"),
        length: Ticks => param("length", Beats, true, None, Positional, "Length in beats"),
        vel: u8 => param("vel", Integer { min: 1, max: 127 }, false, Some("100"), Flag("N"), "MIDI velocity from 1 to 127"),
    } => "note add", Edit, "Add a note", "ff note add t1 C4 0 1 --vel 90";
    TempoSet { bpm: f64 => param("bpm", Float { min: 20.0, max: Some(400.0), unit: "BPM" }, true, None, Positional, "Beats per minute") }
        => "tempo set", Edit, "Set the tempo", "ff tempo set 100";
}

/// Lists all commands and their documentation.
pub fn registry() -> &'static [CommandSpec] {
    SPECS
}

fn unknown_command(name: &str) -> CommandError {
    CommandError::new(
        "unknown_command",
        format!("unknown command {name:?}."),
        "Use ff commands to list commands.",
    )
}

fn lookup(name: &str) -> Result<&'static CommandSpec, CommandError> {
    registry()
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| unknown_command(name))
}

fn field<T: DeserializeOwned>(
    args: &mut Map<String, Value>,
    name: &str,
) -> Result<T, CommandError> {
    serde_json::from_value(args.remove(name).unwrap_or(Value::Null)).map_err(|error| {
        CommandError::new(
            "invalid_argument",
            format!("invalid {name}: {error}"),
            "Use ff commands to check the parameter type.",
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
        let rest = spec.params.iter().find(|p| p.argument == Argument::Rest);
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
                    .find(|p| p.name == key && matches!(p.argument, Flag(_)))
                    .ok_or_else(|| spec.arg_error(&format!("unknown flag --{key}")))?;
                let value = inline
                    .or_else(|| tokens.next())
                    .ok_or_else(|| spec.arg_error(&format!("missing value for --{key}")))?;
                if values
                    .insert(param.name.into(), Value::from(value))
                    .is_some()
                {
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
        if let Some(param) = rest {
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
        let mut values = Map::new();
        for param in self.params {
            let input = args
                .remove(param.name)
                .filter(|v| !v.is_null())
                .or_else(|| param.default.map(Value::from));
            if let Some(input) = input {
                values.insert(param.name.into(), param.parse(input)?);
            } else if param.required {
                return Err(self.arg_error(&format!("missing {}", param.name)));
            }
        }
        if let Some(key) = args.keys().next() {
            return Err(self.arg_error(&format!("unknown argument {key:?}")));
        }
        build(self, values)
    }

    fn arg_error(&self, message: &str) -> CommandError {
        CommandError::new(
            "invalid_argument",
            format!("{}: {message}.", self.name),
            "Use ff commands to check the arguments.",
        )
    }
}

impl ParamSpec {
    fn parse(&self, input: Value) -> Result<Value, CommandError> {
        if self.argument == Argument::Rest {
            if let Value::Array(items) = input
                && (!items.is_empty() || !self.required)
            {
                return items.into_iter().map(|item| self.scalar(item)).collect();
            }
            return Err(self.invalid("expected a nonempty list"));
        }
        self.scalar(input)
    }

    fn scalar(&self, input: Value) -> Result<Value, CommandError> {
        let text = match &input {
            Value::String(text) => text.as_str(),
            Value::Number(_)
                if matches!(
                    self.ty,
                    ParamType::Pitch | Beats | Float { .. } | Integer { .. }
                ) =>
            {
                return self.scalar(Value::String(input.to_string()));
            }
            Value::Bool(_) if matches!(self.ty, ParamType::OnOff) => return Ok(input),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::Array(_)
            | Value::Object(_) => {
                return Err(self.invalid("unexpected value type"));
            }
        };
        match self.ty {
            TrackId | ParamType::NoteId => {
                let prefix = if matches!(self.ty, TrackId) { 't' } else { 'n' };
                if text.strip_prefix(prefix).is_some_and(|id| {
                    !id.starts_with('0')
                        && id.bytes().all(|b| b.is_ascii_digit())
                        && id.parse::<u64>().is_ok()
                }) {
                    Ok(input)
                } else {
                    Err(self.invalid(&format!("expected an ID such as {prefix}1")))
                }
            }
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
                if time < Ticks::ZERO || (self.name == "length" && time == Ticks::ZERO) {
                    return Err(
                        self.invalid("expected a nonnegative time or positive length in beats")
                    );
                }
                Ok(Value::from(time.beats()))
            }
            Float { min, max, unit } => text
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= min && max.is_none_or(|limit| *n <= limit))
                .map(Value::from)
                .ok_or_else(|| {
                    self.invalid(&max.map_or_else(
                        || format!("expected at least {min} {unit}"),
                        |max| format!("must be between {min} and {max} {unit}"),
                    ))
                }),
            Integer { min, max } => text
                .parse::<i64>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .map(Value::from)
                .ok_or_else(|| self.invalid(&format!("expected an integer from {min} to {max}"))),
            ParamType::OnOff => match text {
                "on" => Ok(Value::Bool(true)),
                "off" => Ok(Value::Bool(false)),
                _ => Err(self.invalid("expected on or off")),
            },
            ParamType::OneOf { values } if !values.contains(&text) => {
                Err(self.invalid(&format!("expected one of {}", values.join(", "))))
            }
            ParamType::OneOf { .. } | Text | ParamType::FilePath => Ok(input),
        }
    }

    fn invalid(&self, detail: &str) -> CommandError {
        let (code, message, hint) = match self.name {
            "bpm" => (
                "invalid_tempo",
                "tempo must be from 20 to 400 BPM.".into(),
                "Pass a BPM in that range.",
            ),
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
            "vel" => (
                "invalid_velocity",
                "velocity must be from 1 to 127.".into(),
                "Pass --vel with a value in that range.",
            ),
            _ => (
                "invalid_argument",
                format!("invalid {}: {detail}.", self.name),
                "Use ff commands to check the parameter type.",
            ),
        };
        CommandError::new(code, message, hint)
    }
}
