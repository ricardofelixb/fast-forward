//! Stable note edges from successive mono capture windows.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::pitch::{
    MAX_HOP_FRAMES, MAX_WINDOW_FRAMES, MIN_CLARITY, MIN_RMS_DBFS, PitchDetector, PitchEstimate,
    level,
};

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
// A neighboring key can be vibrato or drift. Switch quickly on a full step
// from the singer's settled pitch; otherwise require longer agreement.
const NEIGHBOR_HOPS: u8 = 6;
const STEP_SEMITONES: f64 = 0.93;
const CENTER_FOLLOW: f64 = 0.025;
const CENTER_LIMIT: f64 = 0.35;
const HIGH_TRANSIENT_HZ: f64 = 659.255; // E5; the click can alias into this register.
const TRANSIENT_SPREAD_DB: f64 = 6.0;
const REBOUND_HOPS: u8 = 8;
const MAX_HISTORY_FRAMES: usize = MAX_WINDOW_FRAMES + REBOUND_HOPS as usize * MAX_HOP_FRAMES;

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
            window: vec![0.0; MAX_HISTORY_FRAMES].into_boxed_slice(),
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
        // Keep pre-attack samples in reach even when voicing returns late in a rise.
        let history = input.detector.window_frames()
            + usize::from(REBOUND_HOPS) * input.detector.hop_frames();
        let window = &mut self.window[..history];
        while !samples.is_empty() {
            let count = (self.next_window - self.filled).min(samples.len());
            let (head, tail) = samples.split_at(count);
            samples = tail;
            window[self.filled..self.filled + count].copy_from_slice(head);
            input.next_frame += count as u64;
            self.filled += count;
            if self.filled == self.next_window {
                let hop = input.detector.hop_frames();
                let previous = self.notes.held;
                let restart = self.notes.analyze(&input.detector, &window[..self.filled]);
                if restart || previous != self.notes.held {
                    if let Some(pitch) = previous {
                        emit(input.edge(pitch, 0));
                    }
                    if let Some(pitch) = self.notes.held {
                        emit(input.edge(pitch, 100));
                    }
                }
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

// A short, high transient can look periodic even after it ends because the
// lag comparisons still include the pulse. Check the whole short window,
// not just the samples that happened to agree with the estimated period.
fn spans_short_window(pcm: &[f32], pitch_dbfs: f64) -> bool {
    let third = pcm.len() / 3;
    let (Some(first), Some(middle), Some(last)) = (
        level(&pcm[..third]),
        level(&pcm[third..2 * third]),
        level(&pcm[2 * third..]),
    ) else {
        return false;
    };
    let loudest = pitch_dbfs.max(first).max(middle).max(last);
    first.min(middle).min(last) >= (loudest - TRANSIENT_SPREAD_DB).max(MIN_RMS_DBFS)
}

fn midi(pitch: PitchEstimate) -> f64 {
    69.0 + 12.0 * (pitch.hz / 440.0).log2()
}

#[derive(Debug)]
struct Notes {
    held: Option<u8>,
    center: f64,
    articulation: Articulation,
    run: Run,
    noise_dbfs: f64,
    analysis: Option<HumAnalysis>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            held: None,
            center: 0.0,
            articulation: Articulation::default(),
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
        hops: u8,
    },
    Unvoiced(u8),
}

impl Notes {
    fn analyze(&mut self, detector: &PitchDetector, pcm: &[f32]) -> bool {
        let newest = level(&pcm[pcm.len() - detector.hop_frames()..]);
        let pitch_window = &pcm[pcm.len().saturating_sub(detector.window_frames())..];
        let analysis = detector.analyze(pitch_window).map(|(dbfs, pitch)| {
            let pitch = pitch.filter(|pitch| {
                pitch.hz < HIGH_TRANSIENT_HZ
                    || self.held.is_some_and(|held| {
                        (midi(*pitch) - f64::from(held)).abs() <= HOLD_SEMITONES
                    })
                    || spans_short_window(&pcm[pcm.len() - detector.short_frames()..], dbfs)
            });
            (dbfs, pitch)
        });
        let center = self.center;
        self.observe(analysis, newest, |rise_age| {
            let hz = 440.0 * 2.0_f64.powf((center - 69.0) / 12.0);
            detector.matches_before_rise(pcm, hz, rise_age)
        })
    }

    fn observe(
        &mut self,
        analysis: Option<(f64, Option<PitchEstimate>)>,
        newest: Option<f64>,
        rise_matches: impl FnOnce(u8) -> bool,
    ) -> bool {
        let previous = self.held;
        let threshold = (self.noise_dbfs + NOISE_MARGIN_DB).clamp(MIN_RMS_DBFS, MAX_ATTACK_DBFS);
        if let Some(level) = newest {
            self.articulation
                .observe(level, threshold, previous.is_some(), rise_matches);
        } else {
            self.articulation = Articulation::default();
        }
        let Some((input_dbfs, estimate)) = analysis else {
            self.miss();
            self.articulation.confirm(false);
            self.analysis = None;
            return false;
        };
        let estimate = estimate.filter(|estimate| estimate.clarity >= MIN_CLARITY);
        self.update_noise_floor(input_dbfs, estimate.is_some());
        let threshold_dbfs =
            (self.noise_dbfs + NOISE_MARGIN_DB).clamp(MIN_RMS_DBFS, MAX_ATTACK_DBFS);
        let signal = self.decide(
            input_dbfs,
            threshold_dbfs,
            estimate.map(|pitch| (pitch, midi(pitch))),
        );
        if matches!(signal, HumSignal::TooQuiet | HumSignal::UnclearPitch) {
            self.miss();
        }
        self.analysis = Some(HumAnalysis {
            input_dbfs,
            threshold_dbfs,
            signal,
        });
        if self.held != previous {
            self.articulation.started();
            return false;
        }
        self.articulation
            .confirm(previous.zip(estimate).is_some_and(|(held, pitch)| {
                signal == HumSignal::Detected(held) && pitch.clarity >= SWITCH_CLARITY
            }))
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
    fn decide(
        &mut self,
        level: f64,
        threshold: f64,
        estimate: Option<(PitchEstimate, f64)>,
    ) -> HumSignal {
        if let (Some(held), Some((_, midi))) = (self.held, estimate)
            && (midi - f64::from(held)).abs() <= HOLD_SEMITONES
            && level >= (threshold - HOLD_MARGIN_DB).max(MIN_RMS_DBFS)
        {
            self.run = Run::None;
            let held_center = f64::from(held);
            self.center = (self.center + CENTER_FOLLOW * (midi - self.center))
                .clamp(held_center - CENTER_LIMIT, held_center + CENTER_LIMIT);
            return HumSignal::Detected(held);
        }
        if level < threshold {
            return HumSignal::TooQuiet;
        }
        let Some((estimate, midi)) = estimate else {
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
        let (hops, stable) = match self.run {
            Run::Attack {
                pitch: candidate,
                midi: earlier,
                hops,
            } if candidate == pitch => {
                (hops.saturating_add(1), (midi - earlier).abs() <= agreement)
            }
            _ => (1, false),
        };
        let neighbor = self.held.is_some_and(|held| held.abs_diff(pitch) == 1);
        let small_step = neighbor && (midi - self.center).abs() < STEP_SEMITONES;
        if stable && hops >= if small_step { NEIGHBOR_HOPS } else { 2 } {
            self.held = Some(pitch);
            self.center = midi;
            self.run = Run::None;
            HumSignal::Detected(pitch)
        } else {
            self.run = Run::Attack { pitch, midi, hops };
            HumSignal::ConfirmingPitch
        }
    }
}

/// A voiced rebound can mark a new syllable without a pitch change. Measure
/// it over fresh hops, not over the longer pitch window that smears attacks.
#[derive(Debug)]
struct Articulation {
    peak: f64,
    valley: f64,
    last: f64,
    since_start: u8,
    rebound: Option<Rebound>,
    confirmed: u8,
}

#[derive(Debug)]
struct Rebound {
    age: u8,
    valley: f64,
    voiced: bool,
}

impl Default for Articulation {
    fn default() -> Self {
        Self {
            peak: -120.0,
            valley: -120.0,
            last: -120.0,
            since_start: 0,
            rebound: None,
            confirmed: 0,
        }
    }
}

impl Articulation {
    fn observe(
        &mut self,
        level: f64,
        threshold: f64,
        holding: bool,
        rise_matches: impl FnOnce(u8) -> bool,
    ) {
        self.since_start = self.since_start.saturating_add(1);
        if let Some(rebound) = &mut self.rebound {
            rebound.age += 1;
            if rebound.age > REBOUND_HOPS || (!rebound.voiced && level < rebound.valley + 4.0) {
                self.rebound = None;
            }
        }
        if !holding {
            self.peak = level;
            self.valley = level;
            self.rebound = None;
        } else if self.since_start >= 8
            && self.rebound.is_none()
            && level >= self.valley + 7.0
            && self.valley >= threshold + 2.0
            && self.valley <= self.peak - 2.0
            && level >= self.last + 1.0
        {
            // Silence below the floor is not a syllable. Keep bridging short
            // capture gaps rather than restarting at every recovery from silence.
            self.rebound = Some(Rebound {
                age: 0,
                valley: self.valley,
                voiced: false,
            });
            self.confirmed = 0;
            self.peak = level;
            self.valley = level;
        } else {
            self.peak = level.max(self.peak - 0.25);
            self.valley = level.min(self.valley + 0.4);
        }
        // An attack can begin with a consonant. Look for the held pitch while
        // its energy is still elevated, not after the old vowel has returned.
        if let Some(rebound) = &mut self.rebound
            && !rebound.voiced
        {
            rebound.voiced = rise_matches(rebound.age);
        }
        self.last = level;
    }

    fn confirm(&mut self, voiced: bool) -> bool {
        // Wait 20 ms after the rise so the confirmation is not just the old vowel.
        if self
            .rebound
            .as_ref()
            .is_none_or(|rise| rise.age < 2 || !rise.voiced)
            || !voiced
        {
            self.confirmed = 0;
            return false;
        }
        self.confirmed += 1;
        if self.confirmed < 2 {
            return false;
        }
        self.started();
        true
    }

    fn started(&mut self) {
        self.rebound = None;
        self.since_start = 0;
        self.confirmed = 0;
        self.peak = self.last;
        self.valley = self.last;
    }
}
