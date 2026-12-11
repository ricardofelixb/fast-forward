//! Stereo parametric equalizer for track inserts.
//!
//! Keep one [`Equalizer`] per signal path, owned by the audio processor. Prepare
//! [`EqSettings`] and construct or drop the processor outside the audio callback.
//! Pass the prepared settings to [`Equalizer::set_settings`] between frames or
//! buffers. When switching sample rates, submit the new settings before the
//! first frame at the new rate. Use [`Equalizer::new`] for a new stream with no tail.
//!
//! ```
//! use ff_dsp::eq::{EqSettings, Equalizer, FLAT_BANDS};
//!
//! # fn main() -> Result<(), ff_dsp::eq::EqError> {
//! let rate = 48_000;
//! let mut eq = Equalizer::new(EqSettings::flat(rate)?);
//! let mut bands = FLAT_BANDS;
//! bands[1].frequency_hz = 750.0;
//! bands[1].gain_db = -6.0;
//! let settings = EqSettings::new(rate, bands)?;
//! eq.set_settings(settings);
//! let output = eq.process([0.25, -0.25]);
//! # let _ = output;
//! # Ok(())
//! # }
//! ```

pub(crate) mod biquad;
mod transition;

use std::fmt;

use biquad::{Coefficients, Section};
use transition::{History, Replay, Transition};

use crate::{effects::Stereo, frames};

/// The number of independently configurable bands in an equalizer.
pub const BAND_COUNT: usize = 4;
pub(crate) const PEAK_Q: std::ops::RangeInclusive<f64> = 0.1..=12.0;

/// The filter shape of a band.
#[derive(Clone, Copy, Debug)]
pub enum EqBandKind {
    /// Boosts or cuts frequencies below the band's frequency.
    LowShelf,
    /// Boosts or cuts around the band's frequency.
    Peak {
        /// Quality factor. Higher values affect a narrower range.
        q: f64,
    },
    /// Boosts or cuts frequencies above the band's frequency.
    HighShelf,
}

/// The requested settings for a single band.
#[derive(Clone, Copy, Debug)]
pub struct EqBand {
    /// Filter shape and, for a peak, its Q.
    pub kind: EqBandKind,
    /// Peak centre or shelf midpoint in Hz.
    pub frequency_hz: f64,
    /// Boost or cut in dB. At zero the band passes audio unchanged.
    pub gain_db: f64,
}

/// Starting settings for two shelves and two peaks, all at unity gain.
pub const FLAT_BANDS: [EqBand; BAND_COUNT] = [
    EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 100.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::Peak { q: 1.0 },
        frequency_hz: 400.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::Peak { q: 1.0 },
        frequency_hz: 1_500.0,
        gain_db: 0.0,
    },
    EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 3_000.0,
        gain_db: 0.0,
    },
];

/// An invalid equalizer setting. Band indices are zero-based.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EqError {
    /// The sample rate is outside 8,000 to 384,000 Hz.
    SampleRate,
    /// A band's frequency is outside the range for this sample rate.
    Frequency(usize),
    /// A band's gain is outside -24 to +24 dB.
    Gain(usize),
    /// A peak band's Q is outside 0.1 to 12.
    Q(usize),
}

impl fmt::Display for EqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SampleRate => f.write_str("EQ sample rate must be in 8000..=384000 Hz"),
            Self::Frequency(band) => write!(
                f,
                "EQ band {band} frequency must be in 20..=min(20000, 0.49 * sample rate) Hz"
            ),
            Self::Gain(band) => write!(f, "EQ band {band} gain must be in -24..=24 dB"),
            Self::Q(band) => write!(f, "EQ band {band} Q must be in 0.1..=12"),
        }
    }
}

impl std::error::Error for EqError {}

/// Validated filter coefficients for a particular sample rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    coefficients: [Option<Coefficients>; BAND_COUNT],
    rate: u32,
    fade_frames: usize,
    warm_frames: usize,
}

impl EqSettings {
    /// Prepares a unity-gain equalizer at `rate` Hz.
    ///
    /// # Errors
    /// Returns [`EqError::SampleRate`] unless `rate` is in 8,000 to 384,000 Hz.
    pub fn flat(rate: u32) -> Result<Self, EqError> {
        Self::new(rate, FLAT_BANDS)
    }

    /// Validates the bands and computes their coefficients at `rate` Hz.
    /// Each slot can use any filter shape. The shelves use a fixed slope.
    ///
    /// # Errors
    /// Returns the first invalid setting, even for bands at zero gain. Rates must be
    /// in 8,000 to 384,000 Hz. The frequency range is 20 Hz to the smaller of
    /// 20,000 Hz and 0.49 times the sample rate, leaving room below Nyquist.
    /// Gain is -24 to +24 dB and peak Q is 0.1 to 12. All bounds are inclusive.
    pub fn new(rate: u32, bands: [EqBand; BAND_COUNT]) -> Result<Self, EqError> {
        if !(8_000..=384_000).contains(&rate) {
            return Err(EqError::SampleRate);
        }
        let rate_hz = f64::from(rate);
        for (i, band) in bands.into_iter().enumerate() {
            band.validate(rate_hz, i)?;
        }
        let coefficients =
            bands.map(|band| (band.gain_db != 0.0).then(|| Coefficients::for_band(band, rate_hz)));
        Ok(Self {
            coefficients,
            rate,
            fade_frames: frames(0.01, rate),
            warm_frames: warm_frames(&coefficients),
        })
    }
}

fn warm_frames(coefficients: &[Option<Coefficients>; BAND_COUNT]) -> usize {
    let active = coefficients.iter().flatten();
    let radius = active
        .clone()
        .map(|band| band.pole_radius())
        .fold(0.0, f64::max);
    // Budget at least 12 time constants of the slowest pole. Allow more for
    // cascaded sections, whose combined decay can include polynomial terms.
    let time_constants = 10.0 + 2.0 * active.count() as f64;
    frames(-time_constants / radius.ln(), 1)
}

impl EqBand {
    fn validate(self, rate: f64, index: usize) -> Result<(), EqError> {
        if !(20.0..=(0.49 * rate).min(20_000.0)).contains(&self.frequency_hz) {
            return Err(EqError::Frequency(index));
        }
        if !(-24.0..=24.0).contains(&self.gain_db) {
            return Err(EqError::Gain(index));
        }
        if let EqBandKind::Peak { q } = self.kind
            && !PEAK_Q.contains(&q)
        {
            return Err(EqError::Q(index));
        }
        Ok(())
    }
}

/// Four cascaded stereo filter sections with no added latency.
#[derive(Debug)]
pub struct Equalizer {
    sections: [Section; BAND_COUNT],
    active_coefficients: [Option<Coefficients>; BAND_COUNT],
    history: History,
    input_rate: u32,
    transition: Option<Transition>,
    queued: Option<EqSettings>,
}

impl Equalizer {
    /// Starts with the given settings and allocates 1 MiB of stereo history.
    /// Construct and drop outside the audio callback.
    pub fn new(settings: EqSettings) -> Self {
        Self {
            sections: settings.coefficients.map(Section::new),
            active_coefficients: settings.coefficients,
            history: History::new(),
            input_rate: settings.rate,
            transition: None,
            queued: None,
        }
    }

    /// Submits prepared settings without allocating or computing coefficients.
    /// A new edit replaces a warming target only if it can be ready sooner,
    /// counting replay and warm-up already done. Otherwise, or once a fade
    /// starts, only the latest edit is queued until the transition completes.
    ///
    /// The old path stays audible while the target replays recent stereo input
    /// and catches up, then the two full paths crossfade over 10 ms. If the ring
    /// has overwritten older input needed by the target's poles, the target
    /// also warms on live input. Four 20 Hz peaks at +24 dB and Q12 can take
    /// over 13 seconds to apply at 384 kHz. A queued edit can wait through both
    /// warm-ups, so two such edits can take close to 30 seconds to settle.
    /// That is too slow for interactive editing, though the audio is not delayed.
    /// A rate change discards old-rate history and invalidates in-flight replay.
    pub fn set_settings(&mut self, settings: EqSettings) {
        if self.input_rate != settings.rate {
            self.input_rate = settings.rate;
            self.history.clear();
        }
        let changed = self.active_coefficients != settings.coefficients;
        let horizon = if changed { settings.warm_frames } else { 0 };
        let replay = Replay::new(&self.history, horizon);
        if let Some(transition) = &self.transition {
            if transition.target == settings {
                self.queued = None;
                return;
            }
            if !transition.can_yield_to(settings.rate, &replay) {
                self.queued = Some(settings);
                return;
            }
        }
        self.queued = None;
        self.transition = changed.then(|| Transition::new(settings, replay));
    }

    /// Processes one stereo frame without allocating or clipping.
    /// Input samples should be finite and have normal audio levels.
    /// During warm-up, the target runs at most 16 cascade frames per input frame.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the stereo chain carries f32 audio"
    )]
    pub fn process(&mut self, input: Stereo) -> Stereo {
        let frame = input.map(f64::from);
        let old = process_cascade(&mut self.sections, frame);
        // Replay before appending so a full ring's oldest frame is still valid.
        let output = self
            .transition
            .as_mut()
            .map(|transition| transition.process(&self.history, frame, old));
        self.history.push(input);
        let output = if let Some((output, done)) = output {
            if done {
                self.finish_transition();
            }
            output
        } else {
            old
        };
        output.map(|sample| sample as f32)
    }

    fn finish_transition(&mut self) {
        let transition = self
            .transition
            .take()
            .expect("only a finished fade promotes its target");
        self.sections = transition.next;
        self.active_coefficients = transition.target.coefficients;
        if let Some(settings) = self.queued.take() {
            self.set_settings(settings);
        }
    }
}

fn process_cascade(sections: &mut [Section], input: [f64; 2]) -> [f64; 2] {
    sections
        .iter_mut()
        .fold(input, |frame, section| section.process(frame))
}
