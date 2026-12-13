use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// A time or duration in ticks, at 960 ticks per beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Ticks(i64);

impl Ticks {
    /// The beginning of the beat timeline.
    pub const ZERO: Self = Self(0);
    /// One tick, the shortest note duration.
    pub const ONE: Self = Self(1);
    pub(crate) const BEAT: Self = Self(960);
    pub(crate) const QUARTER_BEAT: Self = Self(Self::BEAT.0 / 4);
    /// One bar of four quarter-note beats.
    pub const BAR: Self = Self(4 * Self::BEAT.0);
    pub(crate) const SIXTEEN_BEATS: Self = Self(16 * 960);
    pub(crate) const INPUT_LIMIT: Self = Self(1 << 51);

    pub(crate) fn plus(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }

    pub(crate) fn minus(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }

    pub(crate) fn times(self, count: u32) -> Self {
        // Even 1000 times the largest supported clip length fits in i64.
        Self(self.0 * i64::from(count))
    }

    pub(crate) const fn from_ticks(ticks: i64) -> Self {
        Self(ticks)
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "Serde passes the field by reference"
    )]
    pub(crate) fn serialize_ticks<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }

    pub(crate) fn passes(self, length: Self) -> u32 {
        u32::try_from((self.0 + length.0 - 1) / length.0)
            .expect("the clip span is bounded to at most 1000 passes")
    }

    pub(crate) fn rescale(self, before: Self, after: Self) -> Self {
        after.scale(i128::from(self.0), i128::from(before.0))
    }

    /// Scales by a ratio from zero to one, rounding half ticks away from zero.
    /// The product of the tick magnitude and numerator plus half the denominator must fit `i128`.
    pub(crate) fn scale(self, numerator: i128, denominator: i128) -> Self {
        let magnitude = i128::from(self.0.unsigned_abs());
        let rounded = (magnitude * numerator + denominator / 2) / denominator;
        let signed = rounded * i128::from(self.0.signum());
        Self(i64::try_from(signed).expect("scaling by a fraction keeps the tick count in range"))
    }

    pub(crate) fn remainder(self, length: Self) -> Self {
        Self(self.0 % length.0)
    }

    pub(crate) fn bar_floor(self) -> Self {
        self.minus(Self(self.0.rem_euclid(Self::BAR.0)))
    }

    pub(crate) fn bar_ceil(self) -> Self {
        self.plus(Self((-self.0).rem_euclid(Self::BAR.0)))
    }

    // A clip may span the largest allowed note start and length, rounded to a bar.
    pub(crate) fn deserialize_clip_length<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let beats = f64::deserialize(deserializer)?;
        Self::try_from(beats).or_else(|_| {
            let whole = (beats * 960.0).trunc();
            // Recover the fraction before rounding: multiplication alone can round twice.
            let ticks = whole + beats.mul_add(960.0, -whole).round();
            Self::from_rounded_ticks(ticks, 2 * Self::INPUT_LIMIT.0 + Self::BAR.0)
                .map_err(de::Error::custom)
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "rounded ticks are range checked"
    )]
    fn from_rounded_ticks(ticks: f64, limit: i64) -> Result<Self, ValueError> {
        if ticks.abs() <= limit as f64 {
            Ok(Self(ticks as i64))
        } else {
            Err(ValueError::Beats)
        }
    }

    /// Converts a beat count, rounding up to the next whole tick if needed.
    ///
    /// # Errors
    /// Returns an error if the beat count is outside the supported range.
    pub fn ceil_beats(beats: f64) -> Result<Self, ValueError> {
        Self::from_rounded_ticks((beats * 960.0).ceil(), Self::INPUT_LIMIT.0)
    }

    /// Adds two times without rounding to or from beats.
    ///
    /// # Errors
    /// Returns an error if the sum is outside the supported input range.
    pub fn checked_add(self, other: Self) -> Result<Self, ValueError> {
        let limit = Self::INPUT_LIMIT.0;
        self.0
            .checked_add(other.0)
            .filter(|ticks| (-limit..=limit).contains(ticks))
            .map(Self)
            .ok_or(ValueError::Beats)
    }

    /// Subtracts two times before converting to beats, preserving whole-tick precision.
    ///
    /// # Errors
    /// Returns an error if the difference is outside the supported input range.
    pub fn checked_sub(self, other: Self) -> Result<Self, ValueError> {
        let limit = Self::INPUT_LIMIT.0;
        self.0
            .checked_sub(other.0)
            .filter(|ticks| (-limit..=limit).contains(ticks))
            .map(Self)
            .ok_or(ValueError::Beats)
    }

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

    fn try_from(beats: f64) -> Result<Self, Self::Error> {
        // Leave enough float precision to round trip through decimal beats.
        Self::from_rounded_ticks((beats * 960.0).round(), Self::INPUT_LIMIT.0)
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
    /// Middle C (C4, MIDI note 60).
    pub const MIDDLE_C: Self = Self(60);

    pub(crate) const fn from_midi(midi: u8) -> Self {
        assert!(midi <= 127, "factory pitch must be a MIDI note");
        Self(midi)
    }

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
