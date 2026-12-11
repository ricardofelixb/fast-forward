//! Stereo parametric equalizer for track inserts.
//!
//! Keep one [`Equalizer`] per signal path, owned by the audio processor. Prepare
//! [`EqSettings`] and construct or drop the processor outside the audio callback.
//! Pass the prepared settings to [`Equalizer::set_settings`] between frames or
//! buffers. When switching sample rates, submit the new settings before the
//! first frame at the new rate. Use [`Equalizer::new`] for a new stream with no tail.
//!
//! ```
//! use ff_dsp::eq::{EqBandKind, EqSettings, Equalizer, FLAT_BANDS};
//!
//! # fn main() -> Result<(), ff_dsp::eq::EqError> {
//! let rate = 48_000;
//! let mut eq = Equalizer::new(&EqSettings::flat(rate)?);
//! let mut bands = FLAT_BANDS;
//! bands[0].kind = EqBandKind::HighPass { slope_db: 24 };
//! bands[1].frequency_hz = 750.0;
//! bands[1].gain_db = -6.0;
//! let settings = EqSettings::new(rate, bands)?;
//! eq.set_settings(&settings);
//! let output = eq.process([0.25, -0.25]);
//! # let _ = output;
//! # Ok(())
//! # }
//! ```

pub(crate) mod biquad;
mod transition;

use std::{f64::consts::TAU, fmt};

use biquad::{Coefficients, Section};
use transition::{History, Replay, Transition};

use crate::{effects::Stereo, frames};

/// The number of independently configurable bands in an equalizer.
pub const BAND_COUNT: usize = 8;
const MAX_SECTIONS: usize = 4;
type BandCoefficients = [Option<Coefficients>; MAX_SECTIONS];
type Sections = [Section; BAND_COUNT * MAX_SECTIONS];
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
    /// Attenuates frequencies below the corner.
    HighPass {
        /// Attenuation in dB per octave.
        slope_db: u8,
    },
    /// Attenuates frequencies above the corner.
    LowPass {
        /// Attenuation in dB per octave.
        slope_db: u8,
    },
}

/// The requested settings for a single band.
#[derive(Clone, Copy, Debug)]
pub struct EqBand {
    /// Filter shape and its shape-specific control.
    pub kind: EqBandKind,
    /// Peak centre, shelf midpoint or pass filter's -3 dB corner, in Hz.
    pub frequency_hz: f64,
    /// Boost or cut in dB. Pass filters require zero and stay active.
    pub gain_db: f64,
}

/// Starting settings for two shelves and six peaks, all at unity gain.
pub const FLAT_BANDS: [EqBand; BAND_COUNT] = [
    EqBand {
        kind: EqBandKind::LowShelf,
        frequency_hz: 80.0,
        gain_db: 0.0,
    },
    flat_peak(160.0),
    flat_peak(320.0),
    flat_peak(640.0),
    flat_peak(1_280.0),
    flat_peak(2_560.0),
    flat_peak(5_120.0),
    EqBand {
        kind: EqBandKind::HighShelf,
        frequency_hz: 10_000.0,
        gain_db: 0.0,
    },
];

const fn flat_peak(frequency_hz: f64) -> EqBand {
    EqBand {
        kind: EqBandKind::Peak { q: 1.0 },
        frequency_hz,
        gain_db: 0.0,
    }
}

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
    /// A pass band's gain is not zero.
    PassGain(usize),
    /// A pass band's slope is not 12, 24 or 48 dB per octave.
    Slope(usize),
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
            Self::PassGain(band) => write!(f, "EQ pass band {band} gain must be zero"),
            Self::Slope(band) => write!(
                f,
                "EQ pass band {band} slope must be 12, 24 or 48 dB per octave"
            ),
        }
    }
}

impl std::error::Error for EqError {}

/// Validated filter coefficients for a particular sample rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    coefficients: [BandCoefficients; BAND_COUNT],
    rate: u32,
    fade_frames: usize,
    warm_frames: usize,
}

/// Returns the cascade's steady-state magnitude in dB at `hz`.
///
/// Returns NaN for invalid settings or frequencies outside DC to Nyquist.
/// If sampling many frequencies, prepare [`EqSettings`] once and use its
/// [`EqSettings::response_db`] method instead.
#[must_use]
pub fn response_db(bands: &[EqBand], rate: u32, hz: f64) -> f64 {
    sum_response(
        rate,
        hz,
        bands
            .iter()
            .enumerate()
            .map(|(i, band)| band.coefficients(f64::from(rate), i)),
    )
}

fn sum_response(
    rate: u32,
    hz: f64,
    bands: impl Iterator<Item = Result<BandCoefficients, EqError>>,
) -> f64 {
    if !(8_000..=384_000).contains(&rate) || !(0.0..=f64::from(rate) / 2.0).contains(&hz) {
        return f64::NAN;
    }
    let (sin, cos) = (TAU * hz / f64::from(rate)).sin_cos();
    let mut db = 0.0;
    for band in bands {
        let Ok(sections) = band else { return f64::NAN };
        for section in sections.into_iter().flatten() {
            db += section.response_db(sin, cos);
        }
    }
    db
}

impl EqSettings {
    /// Prepares a unity-gain equalizer at `rate` Hz.
    ///
    /// # Errors
    /// Returns [`EqError::SampleRate`] unless `rate` is in 8,000 to 384,000 Hz.
    pub fn flat(rate: u32) -> Result<Self, EqError> {
        Self::new(
            rate,
            FLAT_BANDS.map(|mut band| {
                band.frequency_hz = band.frequency_hz.min(frequency_ceiling(f64::from(rate)));
                band
            }),
        )
    }

    /// Validates the bands and computes their coefficients at `rate` Hz.
    /// Each slot can use any filter shape. The shelves use a fixed slope.
    ///
    /// # Errors
    /// Returns the first invalid setting, even for bands at zero gain. Rates must be
    /// in 8,000 to 384,000 Hz. The frequency range is 20 Hz to the smaller of
    /// 20,000 Hz and 0.49 times the sample rate, leaving room below Nyquist.
    /// Gain is -24 to +24 dB and peak Q is 0.1 to 12. All bounds are inclusive.
    /// Pass bands require zero gain and a 12, 24 or 48 dB/octave slope.
    pub fn new(rate: u32, bands: [EqBand; BAND_COUNT]) -> Result<Self, EqError> {
        if !(8_000..=384_000).contains(&rate) {
            return Err(EqError::SampleRate);
        }
        let rate_hz = f64::from(rate);
        let mut coefficients = [[None; MAX_SECTIONS]; BAND_COUNT];
        for (i, band) in bands.into_iter().enumerate() {
            coefficients[i] = band.coefficients(rate_hz, i)?;
        }
        Ok(Self {
            coefficients,
            rate,
            fade_frames: frames(0.01, rate),
            warm_frames: warm_frames(&coefficients),
        })
    }

    /// Returns the same response as [`response_db`] using these prepared coefficients.
    #[must_use]
    pub fn response_db(&self, hz: f64) -> f64 {
        sum_response(self.rate, hz, self.coefficients.into_iter().map(Ok))
    }

    fn sections(&self) -> Sections {
        // Pack the active sections in band order so the audio callback stops
        // at the first empty slot, even when several bands are flat.
        let mut active = self.coefficients.iter().flatten().flatten().copied();
        std::array::from_fn(|_| Section::new(active.next()))
    }
}

pub(super) fn frequency_ceiling(rate: f64) -> f64 {
    (0.49 * rate).min(20_000.0)
}

fn warm_frames(coefficients: &[BandCoefficients; BAND_COUNT]) -> usize {
    let active = coefficients.iter().flatten().flatten();
    let radius = active
        .clone()
        .map(|section| section.pole_radius())
        .fold(0.0, f64::max);
    // Budget at least 12 time constants of the slowest pole. Allow more for
    // cascaded sections, whose combined decay can include polynomial terms.
    let time_constants = 10.0 + 2.0 * active.count() as f64;
    frames(-time_constants / radius.ln(), 1)
}

impl From<ff_core::EqBand> for EqBand {
    fn from(band: ff_core::EqBand) -> Self {
        use ff_core::EqBandKind as Saved;

        Self {
            kind: match band.kind {
                Saved::LowShelf => EqBandKind::LowShelf,
                Saved::Peak { q } => EqBandKind::Peak { q },
                Saved::HighShelf => EqBandKind::HighShelf,
                Saved::HighPass { slope_db } => EqBandKind::HighPass { slope_db },
                Saved::LowPass { slope_db } => EqBandKind::LowPass { slope_db },
            },
            frequency_hz: band.frequency_hz,
            gain_db: band.gain_db,
        }
    }
}

impl EqBand {
    fn coefficients(self, rate: f64, index: usize) -> Result<BandCoefficients, EqError> {
        if !(20.0..=frequency_ceiling(rate)).contains(&self.frequency_hz) {
            return Err(EqError::Frequency(index));
        }
        let mut result = [None; MAX_SECTIONS];
        if let EqBandKind::HighPass { slope_db } | EqBandKind::LowPass { slope_db } = self.kind {
            if self.gain_db != 0.0 {
                return Err(EqError::PassGain(index));
            }
            // Butterworth pole Qs, ordered from least to most resonant.
            let qs: &[f64] = match slope_db {
                12 => &[std::f64::consts::FRAC_1_SQRT_2],
                24 => &[0.541_196_10, 1.306_562_96],
                48 => &[0.509_795_58, 0.601_344_89, 0.899_976_22, 2.562_915_45],
                _ => return Err(EqError::Slope(index)),
            };
            let highpass = matches!(self.kind, EqBandKind::HighPass { .. });
            for (section, &q) in result.iter_mut().zip(qs) {
                *section = Some(Coefficients::pass(self.frequency_hz, rate, q, highpass));
            }
            return Ok(result);
        }
        if !(-24.0..=24.0).contains(&self.gain_db) {
            return Err(EqError::Gain(index));
        }
        if let EqBandKind::Peak { q } = self.kind
            && !PEAK_Q.contains(&q)
        {
            return Err(EqError::Q(index));
        }
        result[0] = (self.gain_db != 0.0).then(|| Coefficients::for_band(self, rate));
        Ok(result)
    }
}

/// Eight cascaded stereo EQ bands with no added latency.
#[derive(Debug)]
pub struct Equalizer {
    sections: Sections,
    active_coefficients: [BandCoefficients; BAND_COUNT],
    history: History,
    input_rate: u32,
    transition: Option<Transition>,
    queued: Option<EqSettings>,
}

impl Equalizer {
    /// Starts with the given settings and allocates 1 MiB of stereo history.
    /// Construct and drop outside the audio callback.
    pub fn new(settings: &EqSettings) -> Self {
        Self {
            sections: settings.sections(),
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
    /// also warms on live input. Many sections with slow poles can take seconds
    /// to settle at high sample rates. A queued edit may wait through two such
    /// warm-ups, though the audio is not delayed.
    /// A rate change discards old-rate history and invalidates in-flight replay.
    pub fn set_settings(&mut self, settings: &EqSettings) {
        if self.input_rate != settings.rate {
            self.input_rate = settings.rate;
            self.history.clear();
        }
        let changed = self.active_coefficients != settings.coefficients;
        let horizon = if changed { settings.warm_frames } else { 0 };
        let replay = Replay::new(&self.history, horizon);
        if let Some(transition) = &self.transition {
            if transition.target == *settings {
                self.queued = None;
                return;
            }
            if !transition.can_yield_to(settings.rate, &replay) {
                self.queued = Some(*settings);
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
            self.set_settings(&settings);
        }
    }
}

fn process_cascade(sections: &mut [Section], input: [f64; 2]) -> [f64; 2] {
    sections
        .iter_mut()
        .take_while(|section| section.is_active())
        .fold(input, |frame, section| section.process(frame))
}
