use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A time or duration in ticks, at 960 ticks per beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Ticks(i64);

impl Ticks {
    /// The beginning of the beat timeline.
    pub const ZERO: Self = Self(0);
    /// One tick, the shortest note duration.
    pub const ONE: Self = Self(1);
    pub(crate) const SIXTEEN_BEATS: Self = Self(16 * 960);

    /// Returns this time in beats.
    pub fn beats(self) -> f64 {
        self.0 as f64 / 960.0
    }
}

impl From<Ticks> for f64 {
    fn from(value: Ticks) -> Self {
        value.beats()
    }
}

impl TryFrom<f64> for Ticks {
    type Error = ValueError;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "rounded ticks are checked before conversion"
    )]
    fn try_from(beats: f64) -> Result<Self, Self::Error> {
        let ticks = (beats * 960.0).round();
        // Leave enough float precision to round trip through decimal beats.
        if ticks.abs() <= (1_i64 << 51) as f64 {
            Ok(Self(ticks as i64))
        } else {
            Err(ValueError::Beats)
        }
    }
}

impl FromStr for Ticks {
    type Err = ValueError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::try_from(text.parse::<f64>().map_err(|_parse| ValueError::Beats)?)
    }
}

/// A MIDI pitch from 0 through 127.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "PitchInput", into = "u8")]
pub struct Pitch(u8);

#[derive(Deserialize)]
#[serde(untagged)]
enum PitchInput {
    Midi(u8),
    Name(String),
}

impl TryFrom<PitchInput> for Pitch {
    type Error = ValueError;

    fn try_from(input: PitchInput) -> Result<Self, Self::Error> {
        match input {
            PitchInput::Midi(midi) if midi <= 127 => Ok(Self(midi)),
            PitchInput::Midi(_) => Err(ValueError::Pitch),
            PitchInput::Name(name) => name.parse(),
        }
    }
}

impl Pitch {
    /// Returns the MIDI note number.
    pub fn midi(self) -> u8 {
        self.0
    }
}

impl From<Pitch> for u8 {
    fn from(value: Pitch) -> Self {
        value.midi()
    }
}

impl FromStr for Pitch {
    type Err = ValueError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Ok(midi) = text.parse::<u8>() {
            return Self::try_from(PitchInput::Midi(midi));
        }
        let mut chars = text.chars();
        let step = match chars.next() {
            Some('C') => 0,
            Some('D') => 2,
            Some('E') => 4,
            Some('F') => 5,
            Some('G') => 7,
            Some('A') => 9,
            Some('B') => 11,
            _ => return Err(ValueError::Pitch),
        };
        let rest = chars.as_str();
        let (offset, octave) = if let Some(octave) = rest.strip_prefix('#') {
            (1, octave)
        } else if let Some(octave) = rest.strip_prefix('b') {
            (-1, octave)
        } else {
            (0, rest)
        };
        let octave = octave.parse::<i8>().map_err(|_parse| ValueError::Pitch)?;
        let midi = u8::try_from((i16::from(octave) + 1) * 12 + step + offset)
            .map_err(|_range| ValueError::Pitch)?;
        Self::try_from(PitchInput::Midi(midi))
    }
}

/// A value that could not be interpreted as a time or pitch.
#[derive(Debug, thiserror::Error)]
pub enum ValueError {
    /// The beat count is not a finite, representable number.
    #[error("expected a finite beat count in range")]
    Beats,
    /// The pitch is not a supported note name or MIDI number.
    #[error("expected a note name such as C4, F#3 or Bb2, or a MIDI number from 0 to 127")]
    Pitch,
}
