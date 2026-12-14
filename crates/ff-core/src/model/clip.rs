use std::path::{Component, Path};

use serde::{Deserialize, Deserializer, Serialize, de};

use super::{Note, Project, Track, timing::swing_delay};
use crate::{CLIP_LOOPS, CLIP_PITCH_CENTS, CommandError, Pitch, Ticks, registry::TIMING_AMOUNT};

pub(super) const INVALID_CLIP: &str = "clip has an invalid start, length, span, or loop count";

fn note_clip(id: &str) -> CommandError {
    CommandError::new(
        "note_clip",
        format!("{id} is a note clip; it has no audio."),
        "Use the ID of an audio clip.",
    )
}

/// A window of notes or audio that plays one or more times on a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ClipInput")]
pub struct Clip {
    pub(super) id: String,
    pub(super) start: Ticks,
    pub(super) length: Ticks,
    // Store exact ticks: a span can exceed the precision of a decimal beat count.
    #[serde(rename = "span_ticks", serialize_with = "Ticks::serialize_ticks")]
    pub(super) span: Ticks,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) muted: bool,
    pub(super) audio: Option<AudioClip>,
    pub(super) notes: Vec<Note>,
}

#[derive(Deserialize)]
struct ClipInput {
    id: String,
    start: Ticks,
    #[serde(deserialize_with = "Ticks::deserialize_clip_length")]
    length: Ticks,
    span_ticks: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_loops")]
    loops: Option<u32>,
    #[serde(default)]
    muted: bool,
    #[serde(deserialize_with = "deserialize_audio")]
    audio: Option<AudioClip>,
    notes: Vec<Note>,
}

impl TryFrom<ClipInput> for Clip {
    type Error = &'static str;

    fn try_from(input: ClipInput) -> Result<Self, Self::Error> {
        let span = match (input.span_ticks, input.loops) {
            (Some(ticks), None) => Ticks::from_ticks(ticks),
            (None, Some(count)) => input.length.times(count),
            _ => return Err("clip must have either span_ticks or a legacy loop count"),
        };
        let phase = input
            .audio
            .as_ref()
            .map_or(Ticks::ZERO, AudioClip::head_phase);
        if input.length <= Ticks::ZERO
            || phase < Ticks::ZERO
            || phase >= input.length
            || span <= Ticks::ZERO
            || span > Self::max_span(input.length).minus(phase)
        {
            return Err(INVALID_CLIP);
        }
        Ok(Self {
            id: input.id,
            start: input.start,
            length: input.length,
            span,
            muted: input.muted,
            audio: input.audio,
            notes: input.notes,
        })
    }
}

/// The gain curve for an audio clip's fades and incoming crossfade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    /// Gain rises in proportion to time.
    Linear,
    /// Gain follows a quarter sine wave.
    #[default]
    EqualPower,
    /// Gain rises exponentially over 60 dB.
    Exponential,
}

impl FadeCurve {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "Serde passes the field by reference"
    )]
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes the field by reference"
)]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes the field by reference"
)]
fn is_zero_cents(value: &i32) -> bool {
    *value == 0
}

/// The subdivision for an audio clip's swing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SwingGrid {
    /// Eighth notes, two steps per beat.
    #[serde(rename = "1/8")]
    Eighth,
    /// Sixteenth notes, four steps per beat.
    #[serde(rename = "1/16")]
    Sixteenth,
}

impl SwingGrid {
    pub(crate) const VALUES: &[&str] = &[Self::Eighth.name(), Self::Sixteenth.name()];

    /// Returns the grid name used by the command and project file.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
        }
    }

    /// The unswung duration of one step.
    pub fn step(self) -> Ticks {
        match self {
            Self::Eighth => Ticks::QUARTER_BEAT.times(2),
            Self::Sixteenth => Ticks::QUARTER_BEAT,
        }
    }

    /// Computes the same delay as note swing. Out-of-range amounts give no delay.
    pub fn delay(self, amount: f64) -> Ticks {
        if TIMING_AMOUNT.contains(&amount) {
            swing_delay(self.step(), amount)
        } else {
            Ticks::ZERO
        }
    }
}

/// The authored swing settings for an audio clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSwing {
    /// Which steps to swing.
    pub grid: SwingGrid,
    /// Swing strength, from 0 percent to 100 percent.
    pub amount: f64,
}

// A split can start partway through a pass. Later passes restart at the original
// source offset; swing is also anchored there, not at the new clip edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AudioHead {
    #[serde(deserialize_with = "Ticks::deserialize_clip_length")]
    phase: Ticks,
    origin: f64,
}

/// A reference to audio stored outside the project file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    file: String,
    seconds: f64,
    offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<AudioHead>,
    gain_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_tempo: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    swing: Option<AudioSwing>,
    #[serde(default, skip_serializing_if = "is_zero_cents")]
    pitch_cents: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    fade_in: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    fade_out: f64,
    #[serde(default, skip_serializing_if = "FadeCurve::is_default")]
    curve: FadeCurve,
    #[serde(default, skip_serializing_if = "is_zero")]
    crossfade: f64,
}

impl AudioClip {
    pub(super) fn imported(file: String, seconds: f64, tempo: f64) -> Result<Self, CommandError> {
        if !valid_audio_path(&file) || file.contains('\\') || !seconds.is_finite() || seconds <= 0.0
        {
            return Err(CommandError::new(
                "invalid_command",
                "audio import requires a project-relative path and positive duration.",
                "Run fast-forward audio import with the path of an audio file.",
            ));
        }
        Ok(Self {
            file,
            seconds,
            offset: 0.0,
            head: None,
            gain_db: 0.0,
            source_tempo: Some(tempo),
            swing: None,
            pitch_cents: 0,
            fade_in: 0.0,
            fade_out: 0.0,
            curve: FadeCurve::default(),
            crossfade: 0.0,
        })
    }

    pub(super) fn set_offset(&mut self, seconds: f64) -> Result<(), CommandError> {
        if seconds >= self.seconds {
            return Err(CommandError::new(
                "invalid_offset",
                format!(
                    "offset {seconds:?} is past the end of {} ({:.2} s).",
                    self.file, self.seconds
                ),
                "Pass an offset from zero to just before the end of the file.",
            ));
        }
        self.offset = seconds;
        if let Some(head) = &mut self.head {
            head.origin = seconds;
        }
        Ok(())
    }

    pub(super) fn set_source_tempo(&mut self, tempo: Option<f64>) {
        self.source_tempo = tempo;
    }

    pub(super) fn set_swing(&mut self, grid: SwingGrid, amount: f64) {
        self.swing = (amount != 0.0).then_some(AudioSwing { grid, amount });
    }

    pub(super) fn set_gain(&mut self, db: f64) {
        self.gain_db = db;
    }

    pub(super) fn set_pitch(&mut self, cents: i32) -> Result<(), CommandError> {
        if !CLIP_PITCH_CENTS.contains(&cents) {
            return Err(CommandError::new(
                "pitch_out_of_range",
                format!("pitch {cents} cents is outside the one-octave limit."),
                "Reduce the current shift with fast-forward audio pitch, then try again.",
            ));
        }
        self.pitch_cents = cents;
        Ok(())
    }

    /// Returns the path relative to the project folder.
    pub fn file(&self) -> &str {
        &self.file
    }

    /// Returns the duration of the source file in seconds.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// Returns where the first pass starts within the file, in source seconds.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// Returns the source offset for repeats and the origin of the swing grid.
    pub fn loop_offset(&self) -> f64 {
        self.head.as_ref().map_or(self.offset, |head| head.origin)
    }

    pub(super) fn valid_offsets(&self) -> bool {
        (0.0..self.seconds()).contains(&self.loop_offset())
            && self.offset.is_finite()
            && self.offset >= 0.0
    }

    /// Returns how far the first pass has advanced into the loop, in beats.
    pub fn head_phase(&self) -> Ticks {
        self.head.as_ref().map_or(Ticks::ZERO, |head| head.phase)
    }

    /// Returns the clip gain in decibels.
    pub fn gain_db(&self) -> f64 {
        self.gain_db
    }

    /// Returns the source BPM, or `None` for playback at native speed.
    pub fn source_tempo(&self) -> Option<f64> {
        self.source_tempo
    }

    /// Returns the source seconds covered by one beat of clip length.
    pub fn source_seconds_per_beat(&self, project_tempo: f64) -> f64 {
        60.0 / self.source_tempo.unwrap_or(project_tempo)
    }

    /// Returns the ratio of playback duration to source duration.
    pub fn duration_scale(&self, project_tempo: f64) -> f64 {
        self.source_tempo
            .map_or(1.0, |source| source / project_tempo)
    }

    /// Returns the swing settings, or `None` for straight timing.
    pub fn swing(&self) -> Option<AudioSwing> {
        self.swing.filter(|swing| swing.amount != 0.0)
    }

    /// Returns the pitch shift in cents.
    pub fn pitch_cents(&self) -> i32 {
        self.pitch_cents
    }

    /// Returns the first pass's fade-in length in beats.
    pub fn fade_in(&self) -> f64 {
        self.fade_in
    }

    /// Returns the last pass's fade-out length in beats.
    pub fn fade_out(&self) -> f64 {
        self.fade_out
    }

    /// Returns the gain curve used for all fades on this clip.
    pub fn curve(&self) -> FadeCurve {
        self.curve
    }

    /// Returns the requested incoming crossfade length in beats.
    pub fn crossfade(&self) -> f64 {
        self.crossfade
    }
}

pub(crate) fn valid_audio_path(file: &str) -> bool {
    !file.is_empty()
        && file.len() <= 255
        && !Path::new(file).components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
}

fn deserialize_audio<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AudioClip>, D::Error> {
    Option::<AudioClip>::deserialize(deserializer)
}

fn deserialize_loops<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    let Ok(count) = u32::deserialize(deserializer) else {
        return Err(de::Error::custom(INVALID_CLIP));
    };
    if CLIP_LOOPS.contains(&count) {
        Ok(Some(count))
    } else {
        Err(de::Error::custom(INVALID_CLIP))
    }
}

impl Clip {
    pub(super) const fn empty(
        id: String,
        start: Ticks,
        length: Ticks,
        audio: Option<AudioClip>,
    ) -> Self {
        Self {
            id,
            start,
            length,
            span: length,
            muted: false,
            audio,
            notes: Vec::new(),
        }
    }

    /// Returns the project-wide clip ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the start of the clip on the song timeline.
    pub fn start(&self) -> Ticks {
        self.start
    }

    /// Returns the duration of one pass through the clip.
    pub fn length(&self) -> Ticks {
        self.length
    }

    /// Returns the number of passes that start, including a partial last pass.
    pub fn loops(&self) -> u32 {
        self.span.plus(self.head_phase()).passes(self.length)
    }

    fn head_phase(&self) -> Ticks {
        self.audio().map_or(Ticks::ZERO, AudioClip::head_phase)
    }

    pub(super) fn span_for_loops(&self, count: u32) -> Ticks {
        self.length.times(count).minus(self.head_phase())
    }

    /// Returns the longest allowed span for a clip with this pass length.
    pub fn max_span(length: Ticks) -> Ticks {
        length.times(*CLIP_LOOPS.end())
    }

    /// Returns the timeline position of a pass boundary, capped at the clip end.
    pub fn pass_boundary(&self, pass: u32) -> Ticks {
        if pass == 0 {
            self.start
        } else {
            self.start
                .plus(self.span_for_loops(pass.min(self.loops())).min(self.span))
        }
    }

    /// Returns the shorter of the first pass and the arrangement span.
    pub fn first_pass_length(&self) -> Ticks {
        self.pass_boundary(1).minus(self.start)
    }

    /// Returns the length of the final pass, which may be partial.
    pub fn last_pass_length(&self) -> Ticks {
        self.end().minus(self.pass_boundary(self.loops() - 1))
    }

    fn phase_with_length(&self, length: Ticks) -> Ticks {
        self.head_phase()
            .rescale(self.length, length)
            .min(length.minus(Ticks::ONE).max(Ticks::ZERO))
    }

    /// Returns the span after changing the pass length, keeping the same repeat ratio.
    pub fn span_with_length(&self, length: Ticks) -> Ticks {
        self.span
            .plus(self.head_phase())
            .rescale(self.length, length)
            .minus(self.phase_with_length(length))
            .max(Ticks::ONE)
    }

    pub(super) fn set_window_end(&mut self, end: Ticks) {
        let length = end.minus(self.start);
        self.span = self.span_with_length(length);
        let phase = self.phase_with_length(length);
        if let Some(head) = self.audio.as_mut().and_then(|audio| audio.head.as_mut()) {
            head.phase = phase;
        }
        self.length = length;
    }

    pub(super) fn split_audio(&self, left: &mut Self, right: &mut Self, tempo: f64) {
        let Some(audio) = self.audio() else { return };
        let distance = left.span;
        let position = distance.plus(audio.head_phase());
        let phase = position.remainder(self.length);
        let mut left_audio = audio.clone();
        let mut right_audio = audio.clone();
        let origin = audio.loop_offset();
        right_audio.offset = if phase == Ticks::ZERO {
            origin
        } else if distance < self.first_pass_length() {
            audio.offset() + distance.beats() * audio.source_seconds_per_beat(tempo)
        } else {
            origin + phase.beats() * audio.source_seconds_per_beat(tempo)
        };
        right_audio.head = (phase != Ticks::ZERO).then_some(AudioHead { phase, origin });
        left_audio.fade_in = audio.fade_in.min(left.span.beats());
        left_audio.crossfade = audio.crossfade.min(left.span.beats());
        left_audio.fade_out = 0.0;
        right_audio.fade_in = 0.0;
        right_audio.crossfade = 0.0;
        right_audio.fade_out = audio.fade_out.min(right.span.beats());
        left.length = self.length;
        right.length = self.length;
        left.audio = Some(left_audio);
        right.audio = Some(right_audio);
    }

    /// Returns whether the clip is disabled for playback.
    pub const fn muted(&self) -> bool {
        self.muted
    }

    /// Returns the audio reference for an audio clip.
    pub fn audio(&self) -> Option<&AudioClip> {
        self.audio.as_ref()
    }

    /// Returns the audio reference or reports that this is a note clip.
    ///
    /// # Errors
    /// Returns `note_clip` for a clip without audio.
    pub fn require_audio(&self) -> Result<&AudioClip, CommandError> {
        self.audio().ok_or_else(|| note_clip(&self.id))
    }

    pub(super) fn audio_mut(&mut self) -> Result<&mut AudioClip, CommandError> {
        self.audio.as_mut().ok_or_else(|| note_clip(&self.id))
    }

    pub(super) fn set_fade(
        &mut self,
        fade_in: Option<f64>,
        fade_out: Option<f64>,
        curve: Option<FadeCurve>,
    ) -> Result<(), CommandError> {
        let length = self.length.beats();
        let single_pass = self.loops() == 1;
        let audio = self.audio_mut()?;
        let next_in = fade_in.unwrap_or(audio.fade_in);
        let next_out = fade_out.unwrap_or(audio.fade_out);
        if (fade_in.is_some() || fade_out.is_some())
            && (!(0.0..=length).contains(&next_in)
                || !(0.0..=length).contains(&next_out)
                || (single_pass && next_in + next_out > length + length * f64::EPSILON))
        {
            return Err(invalid_fade(length));
        }
        audio.fade_in = next_in;
        audio.fade_out = next_out;
        audio.curve = curve.unwrap_or(audio.curve);
        Ok(())
    }

    pub(super) fn set_crossfade(&mut self, beats: f64) -> Result<(), CommandError> {
        let length = self.length.beats();
        let audio = self.audio_mut()?;
        if !(0.0..=length).contains(&beats) {
            return Err(invalid_fade(length));
        }
        audio.crossfade = beats;
        Ok(())
    }

    /// Returns the exclusive end of the last pass on the song timeline.
    pub fn end(&self) -> Ticks {
        self.start.plus(self.span())
    }

    /// Returns the arrangement duration, including any partial pass.
    pub fn span(&self) -> Ticks {
        self.span
    }

    pub(super) fn window_end(&self) -> Ticks {
        self.start.plus(self.length)
    }

    /// Returns stored notes ordered by start, pitch, then ID.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub(super) fn set_note_pitches(&mut self, pitches: impl IntoIterator<Item = (usize, Pitch)>) {
        for (index, pitch) in pitches {
            self.notes[index].pitch = pitch;
        }
        self.notes.sort_unstable_by(Note::order);
    }

    pub(super) fn move_delta(&self, start: Ticks) -> Result<Ticks, CommandError> {
        let delta = start.minus(self.start);
        if let Some(note) = self.notes.last()
            && note.start.plus(delta) > Ticks::INPUT_LIMIT
        {
            return Err(CommandError::new(
                "invalid_start",
                format!("start would move note {} beyond the beat limit.", note.id),
                "Choose an earlier start.",
            ));
        }
        Ok(delta)
    }

    pub(super) fn shift_by(&mut self, delta: Ticks) {
        self.start = self.start.plus(delta);
        for note in &mut self.notes {
            note.start = note.start.plus(delta);
        }
    }

    pub(super) fn end_to_fit(&self, note_end: Ticks, next_start: Option<Ticks>) -> Ticks {
        let end = self.window_end();
        if self.span == self.length && note_end > end {
            bar_end(note_end, next_start)
        } else {
            end
        }
    }
}

fn invalid_fade(length: f64) -> CommandError {
    CommandError::new(
        "invalid_fade",
        format!("fade does not fit the clip's pass length of {length} beats."),
        "Use non-negative lengths that fit one pass; on a single pass, both fades must fit together.",
    )
}

impl Project {
    /// Finds a clip and its track by the clip's project-wide ID.
    ///
    /// # Errors
    /// Returns `unknown_clip` with the available clips if the ID does not exist.
    pub fn clip(&self, id: &str) -> Result<(&Track, &Clip), CommandError> {
        let (track, clip) = self.clip_index(id)?;
        let track = &self.tracks[track];
        Ok((track, &track.clips[clip]))
    }

    pub(super) fn clip_index(&self, id: &str) -> Result<(usize, usize), CommandError> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(track, t)| {
                t.clips
                    .iter()
                    .position(|clip| clip.id == id)
                    .map(|clip| (track, clip))
            })
            .ok_or_else(|| self.unknown_clip(id))
    }

    fn unknown_clip(&self, id: &str) -> CommandError {
        let mut names = self
            .tracks
            .iter()
            .flat_map(|track| {
                track.clips.iter().map(|clip| {
                    format!(
                        "{} ({}, beats {} to {})",
                        clip.id,
                        track.id(),
                        clip.start.beats(),
                        clip.end().beats()
                    )
                })
            })
            .collect::<Vec<_>>()
            .join(", ");
        if names.is_empty() {
            names.push_str("none");
        }
        CommandError::new(
            "unknown_clip",
            format!("clip {id:?} does not exist. Clips: {names}."),
            "Use fast-forward clip list to find clip IDs.",
        )
    }
}

pub(super) fn bar_end(note_end: Ticks, next_start: Option<Ticks>) -> Ticks {
    let rounded = note_end.bar_ceil();
    next_start.map_or(rounded, |next| rounded.min(next))
}

impl Track {
    /// Returns the incoming crossfade length for a clip index in [`Self::clips`].
    /// A gap, missing neighbor or muted clip gives zero. Each pass limits the length.
    pub fn crossfade_beats(&self, index: usize) -> f64 {
        let Some(clip) = self.clips.get(index) else {
            return 0.0;
        };
        let Some(previous) = index.checked_sub(1).and_then(|i| self.clips.get(i)) else {
            return 0.0;
        };
        if clip.muted || previous.muted {
            return 0.0;
        }
        match (clip.audio(), previous.audio()) {
            (Some(audio), Some(_)) if previous.end() == clip.start() => audio
                .crossfade()
                .min(clip.first_pass_length().beats())
                .min(previous.last_pass_length().beats()),
            _ => 0.0,
        }
    }

    pub(super) fn clip_slot(
        &self,
        subject: std::fmt::Arguments<'_>,
        start: Ticks,
        end: Ticks,
        skip: Option<usize>,
    ) -> Result<usize, CommandError> {
        let mut slot = self.clips.partition_point(|clip| clip.end() <= start);
        if skip == Some(slot) {
            slot += 1;
        }
        if let Some(other) = self.clips.get(slot).filter(|clip| clip.start < end) {
            return Err(CommandError::new(
                "clip_overlap",
                format!(
                    "{subject} would overlap {} (beats {} to {}) on {}.",
                    other.id,
                    other.start.beats(),
                    other.end().beats(),
                    self.id
                ),
                format!("Move or remove {}, or choose another start.", other.id),
            ));
        }
        // The insertion index is for the list after the source has been removed.
        Ok(slot - usize::from(skip.is_some_and(|index| index < slot)))
    }

    // Returns the existing clip's index, or the insertion point for a new clip.
    pub(super) fn placement(&self, start: Ticks) -> Result<usize, usize> {
        let next = self.clips.partition_point(|clip| clip.start <= start);
        if let Some(index) = next.checked_sub(1) {
            let clip = &self.clips[index];
            let end = clip.end();
            if start < end || (clip.span == clip.length && start.minus(end) < Ticks::BAR) {
                return Ok(index);
            }
        }
        Err(next)
    }
}
