//! A spelled root and its scale intervals, independent of playback.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// Splits a pitch shift into the nearest semitone and a remainder from -50 to 49 cents.
#[must_use]
pub fn split_shift(cents: i32) -> (i32, i32) {
    let semitones = cents.div_euclid(100);
    let remainder = cents.rem_euclid(100);
    if remainder >= 50 {
        (semitones + 1, remainder - 100)
    } else {
        (semitones, remainder)
    }
}

/// Formats a pitch shift as signed semitones and any remaining cents.
#[must_use]
pub fn shift_label(cents: i32) -> String {
    let (semitones, remainder) = split_shift(cents);
    let mut label = if semitones == 0 {
        "0 st".into()
    } else {
        format!("{semitones:+} st")
    };
    if remainder != 0 {
        use fmt::Write as _;
        write!(label, " {remainder:+} c").expect("writing to a String cannot fail");
    }
    label
}

// Keep the registry choices, text parser and file spellings in the same table.
macro_rules! spellings {
    ($(#[$meta:meta])* $ty:ident, $field:literal { $($variant:ident => $name:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "&'static str")]
        pub enum $ty {
            $(#[doc = $name] $variant),+
        }

        impl $ty {
            pub(crate) const VALUES: &[&str] = &[$($name),+];

            /// Returns the spelling used in project files and commands.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }

        impl From<$ty> for &'static str {
            fn from(value: $ty) -> Self {
                value.as_str()
            }
        }

        impl FromStr for $ty {
            type Err = String;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                match text {
                    $($name => Ok(Self::$variant),)+
                    _ => Err(format!("unknown scale {} {text:?}", $field)),
                }
            }
        }

        impl TryFrom<String> for $ty {
            type Error = String;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                text.parse()
            }
        }
    };
}

spellings! {
    /// A root spelled as entered. Enharmonic spellings compare equal.
    Root, "root" {
        C => "C", CSharp => "C#", DFlat => "Db", D => "D", DSharp => "D#", EFlat => "Eb",
        E => "E", F => "F", FSharp => "F#", GFlat => "Gb", G => "G", GSharp => "G#",
        AFlat => "Ab", A => "A", ASharp => "A#", BFlat => "Bb", B => "B",
    }
}

impl Root {
    const SHARPS: [Self; 12] = [
        Self::C,
        Self::CSharp,
        Self::D,
        Self::DSharp,
        Self::E,
        Self::F,
        Self::FSharp,
        Self::G,
        Self::GSharp,
        Self::A,
        Self::ASharp,
        Self::B,
    ];

    /// Spells a pitch class with sharps, wrapping at the octave.
    #[must_use]
    pub const fn from_pitch_class(class: u8) -> Self {
        Self::SHARPS[(class % 12) as usize]
    }

    /// Returns the root's pitch class, with C as zero.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub const fn pitch_class(&self) -> u8 {
        match self {
            Self::C => 0,
            Self::CSharp | Self::DFlat => 1,
            Self::D => 2,
            Self::DSharp | Self::EFlat => 3,
            Self::E => 4,
            Self::F => 5,
            Self::FSharp | Self::GFlat => 6,
            Self::G => 7,
            Self::GSharp | Self::AFlat => 8,
            Self::A => 9,
            Self::ASharp | Self::BFlat => 10,
            Self::B => 11,
        }
    }
}

impl PartialEq for Root {
    fn eq(&self, other: &Self) -> bool {
        self.pitch_class() == other.pitch_class()
    }
}

impl Eq for Root {}

spellings! {
    /// A fixed pattern of ascending semitone intervals from the root.
    #[derive(PartialEq, Eq)]
    Mode, "mode" {
        Major => "major", Minor => "minor", HarmonicMinor => "harmonic-minor",
        MelodicMinor => "melodic-minor", Dorian => "dorian", Phrygian => "phrygian",
        Lydian => "lydian", Mixolydian => "mixolydian", Locrian => "locrian",
        MajorPentatonic => "major-pentatonic", MinorPentatonic => "minor-pentatonic",
        Blues => "blues",
    }
}

impl Mode {
    const fn pattern(self) -> (&'static str, &'static [u8]) {
        match self {
            Self::Major => ("maj", &[0, 2, 4, 5, 7, 9, 11]),
            Self::Minor => ("min", &[0, 2, 3, 5, 7, 8, 10]),
            Self::HarmonicMinor => ("hmin", &[0, 2, 3, 5, 7, 8, 11]),
            Self::MelodicMinor => ("mmin", &[0, 2, 3, 5, 7, 9, 11]),
            Self::Dorian => ("dor", &[0, 2, 3, 5, 7, 9, 10]),
            Self::Phrygian => ("phr", &[0, 1, 3, 5, 7, 8, 10]),
            Self::Lydian => ("lyd", &[0, 2, 4, 6, 7, 9, 11]),
            Self::Mixolydian => ("mix", &[0, 2, 4, 5, 7, 9, 10]),
            Self::Locrian => ("loc", &[0, 1, 3, 5, 6, 8, 10]),
            Self::MajorPentatonic => ("pmaj", &[0, 2, 4, 7, 9]),
            Self::MinorPentatonic => ("pmin", &[0, 3, 5, 7, 10]),
            Self::Blues => ("blues", &[0, 3, 5, 6, 7, 10]),
        }
    }

    /// The abbreviation for the transport bar.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub const fn short(&self) -> &'static str {
        self.pattern().0
    }
}

spellings! {
    /// Which way to snap when both scale degrees are equally close.
    #[derive(PartialEq, Eq)]
    Round, "round" { Down => "down", Up => "up" }
}

/// A 12-bit set of pitch classes, with bit zero representing C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitchSet(u16);

impl PitchSet {
    /// Returns whether the set contains a pitch class from 0 through 11.
    pub fn contains(self, pitch_class: u8) -> bool {
        pitch_class < 12 && self.0 & (1 << pitch_class) != 0
    }
}

/// How a detected pitch-class set relates to the song's reference scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    /// Same pitch classes and tonic.
    Same,
    /// Same pitch classes, different tonic.
    Relative,
    /// Changes one degree of the reference scale.
    Near,
    /// Differs by more than one degree.
    Clash,
}

/// A song's spelled root and mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scale {
    /// The tonic, kept as originally spelled.
    pub root: Root,
    /// The interval pattern above the tonic.
    pub mode: Mode,
}

impl Scale {
    fn degrees(self) -> impl Iterator<Item = u8> {
        let root = self.root.pitch_class();
        self.mode
            .pattern()
            .1
            .iter()
            .map(move |step| (root + step) % 12)
    }

    /// Returns the pitch classes in this scale.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub fn pitch_classes(&self) -> PitchSet {
        PitchSet(self.degrees().fold(0, |bits, class| bits | (1 << class)))
    }

    /// Returns whether the MIDI note belongs to this scale, in any octave.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub fn contains(&self, midi: u8) -> bool {
        self.pitch_classes().contains(midi % 12)
    }

    /// Snaps a MIDI pitch to the nearest scale degree, using `round` only for ties.
    ///
    /// # Panics
    /// May panic if `midi` is outside the MIDI range (0–127).
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub fn snap(&self, midi: u8, round: Round) -> u8 {
        let classes = self.pitch_classes();
        if classes.contains(midi % 12) {
            return midi;
        }
        (1..=2)
            .flat_map(|distance| {
                let down = midi.checked_sub(distance);
                let up = midi.checked_add(distance).filter(|&pitch| pitch <= 127);
                match round {
                    Round::Down => [down, up],
                    Round::Up => [up, down],
                }
            })
            .flatten()
            .find(|pitch| classes.contains(pitch % 12))
            .expect("a legal MIDI pitch is within two semitones of every supported scale")
    }

    /// Returns the seven-note reference set, using the parent scale for pentatonic and blues.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies a borrowed receiver"
    )]
    pub fn reference(&self) -> PitchSet {
        let mode = match self.mode {
            Mode::MajorPentatonic => Mode::Major,
            Mode::MinorPentatonic | Mode::Blues => Mode::Minor,
            other => other,
        };
        Self { mode, ..*self }.pitch_classes()
    }

    /// Compares another scale's pitch classes with this song scale's reference.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scale API specifies borrowed scales"
    )]
    pub fn relation(&self, other: &Self) -> Relation {
        let PitchSet(reference) = self.reference();
        let PitchSet(detected) = other.pitch_classes();
        let removed = (reference & !detected).count_ones();
        let added = (detected & !reference).count_ones();
        match removed.max(added) {
            0 if self.root == other.root => Relation::Same,
            0 => Relation::Relative,
            1 => Relation::Near,
            _ => Relation::Clash,
        }
    }

    pub(crate) fn sharp_notes(self) -> impl Iterator<Item = &'static str> {
        self.degrees()
            .map(|class| Root::from_pitch_class(class).as_str())
    }
}

/// Formats a MIDI pitch as a sharp-spelled note name with its octave.
pub fn pitch_name(pitch: u8) -> String {
    let name = Root::from_pitch_class(pitch).as_str();
    let octave = i16::from(pitch / 12) - 1;
    format!("{name}{octave}")
}

impl fmt::Display for Scale {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} {}", self.root.as_str(), self.mode.as_str())
    }
}
