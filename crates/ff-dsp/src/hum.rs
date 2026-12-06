//! Stable note edges from successive mono capture windows.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::pitch::{MAX_WINDOW_FRAMES, MIN_CLARITY, MIN_RMS_DBFS, PitchDetector, PitchEstimate};

#[cfg(test)]
mod tests;

const NOISE_MARGIN_DB: f64 = 10.0;
const MIN_NOISE_DBFS: f64 = -80.0;
const MAX_ATTACK_DBFS: f64 = -24.0;
// At 10 ms per hop, follow sustained increases over seconds, not inhalations.
const NOISE_RISE: f64 = 0.005;
const NOISE_FALL: f64 = 0.2;
const NOISE_DROP_DB: f64 = 6.0;
const HOLD_MARGIN_DB: f64 = 6.0;
// Keep the held key through short breaks in voicing, but not a real pause.
const RELEASE_HOPS: u8 = 14;
const HOLD_SEMITONES: f64 = 0.65;
const ATTACK_AGREEMENT_SEMITONES: f64 = 0.35;
// Overlapping windows can agree on an intermediate semitone during a legato step.
// Require less drift between the unrounded estimates when replacing a held note.
const SWITCH_AGREEMENT_SEMITONES: f64 = 0.25;
const SWITCH_CLARITY: f64 = 0.85;

/// Consecutive mono input frames from one capture route.
#[derive(Debug, Clone, Copy)]
pub struct HumSpan<'a> {
    /// Capture route generation.
    pub generation: u64,
    /// Index of the first sample in this generation.
    pub first_frame: u64,
    /// Actual capture rate in Hz.
    pub rate: u32,
    /// Whether to discard prior evidence even if the frame indices are consecutive.
    pub discontinuity: bool,
    /// Mono PCM, one sample per input frame.
    pub samples: &'a [f32],
}

/// A note transition on the input clock, not an inferred onset or a song time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumNoteEdge {
    /// Capture route generation in which the note was detected.
    pub generation: u64,
    /// Exclusive end of the deciding window, or of the old input on reset.
    pub frame: u64,
    /// Rounded MIDI pitch.
    pub pitch: u8,
    /// 100 for note on, 0 for note off.
    pub velocity: u8,
}

/// What the latest analysis window can tell us, independently of the held MIDI key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "pitch")]
pub enum HumSignal {
    /// Input is below the relevant attack or hold threshold.
    TooQuiet,
    /// Input is loud enough but no stable pitch meets the clarity requirement.
    UnclearPitch,
    /// One pitch estimate needs a second agreeing hop.
    ConfirmingPitch,
    /// A confirmed MIDI pitch.
    Detected(u8),
}

impl fmt::Display for HumSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooQuiet => f.write_str("Too quiet"),
            Self::UnclearPitch => f.write_str("Unclear pitch"),
            Self::ConfirmingPitch => f.write_str("Confirming pitch"),
            Self::Detected(pitch) => write!(f, "Detected MIDI {pitch}"),
        }
    }
}

/// Latest analyzed input and the level needed to start or change a note.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct HumAnalysis {
    /// Window RMS, with digital silence represented as -120 dBFS.
    pub input_dbfs: f64,
    /// Adaptive attack threshold in dBFS.
    pub threshold_dbfs: f64,
    /// Current pitch or the reason one was not confirmed.
    #[serde(flatten)]
    pub signal: HumSignal,
}

/// Analyzes a stream at its capture rate and emits at most one held note at a time.
///
/// Owns one fixed-capacity window and the note state independently of the input
/// span size. Creation allocates the window; processing does not allocate.
#[derive(Debug)]
pub struct HumNoteStream {
    window: Box<[f32]>,
    filled: usize,
    next_window: usize,
    input: Option<Input>,
    notes: Notes,
}

#[derive(Debug)]
struct Input {
    detector: PitchDetector,
    generation: u64,
    rate: u32,
    next_frame: u64,
}

impl Default for HumNoteStream {
    fn default() -> Self {
        Self {
            window: vec![0.0; MAX_WINDOW_FRAMES].into_boxed_slice(),
            filled: 0,
            next_window: 0,
            input: None,
            notes: Notes::default(),
        }
    }
}

impl HumNoteStream {
    /// Latest window on this route, or `None` until enough fresh input arrives.
    pub fn analysis(&self) -> Option<HumAnalysis> {
        self.notes.analysis
    }

    /// Feeds samples and emits transitions in order, with off before on at a switch.
    /// A generation change, nonconsecutive frame, rate change or explicit
    /// discontinuity resets the stream before any new samples are analyzed.
    /// Unsupported rates or spans whose exclusive end does not fit in `u64`
    /// reset the stream without feeding samples.
    pub fn push(&mut self, span: HumSpan<'_>, mut emit: impl FnMut(HumNoteEdge)) {
        let fits = span
            .first_frame
            .checked_add(span.samples.len() as u64)
            .is_some();
        if !fits
            || !self
                .input
                .as_ref()
                .is_some_and(|input| input.continues(span))
        {
            if let Some(off) = self.reset() {
                emit(off);
            }
            if !fits {
                return;
            }
            self.input = PitchDetector::new(span.rate).map(|detector| {
                self.next_window = detector.short_frames();
                Input {
                    detector,
                    generation: span.generation,
                    rate: span.rate,
                    next_frame: span.first_frame,
                }
            });
        }
        self.analyze(span.samples, emit);
    }

    /// Discards all evidence and immediately returns an off if a note was held.
    /// The off uses the old generation and the exclusive end of its accepted
    /// input, even if the next span starts on a different timeline.
    pub fn reset(&mut self) -> Option<HumNoteEdge> {
        self.filled = 0;
        let held = std::mem::take(&mut self.notes).held;
        self.input
            .take()
            .zip(held)
            .map(|(input, pitch)| input.edge(pitch, 0))
    }

    fn analyze(&mut self, mut samples: &[f32], mut emit: impl FnMut(HumNoteEdge)) {
        let Some(input) = &mut self.input else {
            return;
        };
        let window = &mut self.window[..input.detector.window_frames()];
        while !samples.is_empty() {
            let count = (self.next_window - self.filled).min(samples.len());
            let (head, tail) = samples.split_at(count);
            samples = tail;
            window[self.filled..self.filled + count].copy_from_slice(head);
            input.next_frame += count as u64;
            self.filled += count;
            if self.filled == self.next_window {
                let previous = self.notes.held;
                self.notes
                    .observe(input.detector.analyze(&window[..self.filled]));
                if previous != self.notes.held {
                    if let Some(pitch) = previous {
                        emit(input.edge(pitch, 0));
                    }
                    if let Some(pitch) = self.notes.held {
                        emit(input.edge(pitch, 100));
                    }
                }
                let hop = input.detector.hop_frames();
                if self.filled == window.len() {
                    window.copy_within(hop.., 0);
                    self.filled -= hop;
                } else {
                    self.next_window += hop;
                }
            }
        }
    }
}

impl Input {
    fn continues(&self, span: HumSpan<'_>) -> bool {
        let consecutive = self.next_frame == span.first_frame;
        consecutive
            && !span.discontinuity
            && self.rate == span.rate
            && self.generation == span.generation
    }

    fn edge(&self, pitch: u8, velocity: u8) -> HumNoteEdge {
        HumNoteEdge {
            generation: self.generation,
            frame: self.next_frame,
            pitch,
            velocity,
        }
    }
}

#[derive(Debug)]
struct Notes {
    held: Option<u8>,
    run: Run,
    noise_dbfs: f64,
    analysis: Option<HumAnalysis>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            held: None,
            run: Run::None,
            noise_dbfs: -58.0,
            analysis: None,
        }
    }
}

#[derive(Debug, Default)]
enum Run {
    #[default]
    None,
    Attack {
        pitch: u8,
        midi: f64,
    },
    Unvoiced(u8),
}

impl Notes {
    fn observe(&mut self, analysis: Option<(f64, Option<PitchEstimate>)>) {
        let Some((input_dbfs, estimate)) = analysis else {
            self.miss();
            self.analysis = None;
            return;
        };
        let estimate = estimate.filter(|estimate| estimate.clarity >= MIN_CLARITY);
        self.update_noise_floor(input_dbfs, estimate.is_some());
        let threshold_dbfs =
            (self.noise_dbfs + NOISE_MARGIN_DB).clamp(MIN_RMS_DBFS, MAX_ATTACK_DBFS);
        let signal = self.decide(input_dbfs, threshold_dbfs, estimate);
        if matches!(signal, HumSignal::TooQuiet | HumSignal::UnclearPitch) {
            self.miss();
        }
        self.analysis = Some(HumAnalysis {
            input_dbfs,
            threshold_dbfs,
            signal,
        });
    }

    fn update_noise_floor(&mut self, level: f64, voiced: bool) {
        if voiced {
            // Periodicity near the floor can be room noise. A pitched window well
            // below it indicates a stale floor. Leave headroom for the next hop.
            if level <= self.noise_dbfs - NOISE_DROP_DB {
                self.noise_dbfs = (level - NOISE_MARGIN_DB - NOISE_DROP_DB).max(MIN_NOISE_DBFS);
            }
            return;
        }
        let change = level.clamp(MIN_NOISE_DBFS, MAX_ATTACK_DBFS) - self.noise_dbfs;
        let follow = if change > 0.0 { NOISE_RISE } else { NOISE_FALL };
        self.noise_dbfs += follow * change;
    }

    fn miss(&mut self) {
        let count = match self.run {
            Run::Unvoiced(count) => count + 1,
            _ => 1,
        };
        self.run = Run::None;
        if count == RELEASE_HOPS {
            self.held = None;
        } else if self.held.is_some() {
            self.run = Run::Unvoiced(count);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a pitch is rounded and checked against the MIDI bounds before conversion"
    )]
    fn decide(&mut self, level: f64, threshold: f64, estimate: Option<PitchEstimate>) -> HumSignal {
        let pitch = estimate.map(|estimate| 69.0 + 12.0 * (estimate.hz / 440.0).log2());
        if let (Some(held), Some(midi)) = (self.held, pitch)
            && (midi - f64::from(held)).abs() <= HOLD_SEMITONES
            && level >= (threshold - HOLD_MARGIN_DB).max(MIN_RMS_DBFS)
        {
            self.run = Run::None;
            return HumSignal::Detected(held);
        }
        if level < threshold {
            return HumSignal::TooQuiet;
        }
        let Some((estimate, midi)) = estimate.zip(pitch) else {
            return HumSignal::UnclearPitch;
        };
        let pitch = midi.round();
        if !(36.0..=84.0).contains(&pitch)
            || (self.held.is_some() && estimate.clarity < SWITCH_CLARITY)
        {
            return HumSignal::UnclearPitch;
        }
        let pitch = pitch as u8;
        let agreement = if self.held.is_some() {
            SWITCH_AGREEMENT_SEMITONES
        } else {
            ATTACK_AGREEMENT_SEMITONES
        };
        if matches!(self.run, Run::Attack { pitch: candidate, midi: earlier }
            if candidate == pitch && (midi - earlier).abs() <= agreement)
        {
            self.held = Some(pitch);
            self.run = Run::None;
            HumSignal::Detected(pitch)
        } else {
            self.run = Run::Attack { pitch, midi };
            HumSignal::ConfirmingPitch
        }
    }
}
