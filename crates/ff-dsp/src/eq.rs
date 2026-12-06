//! Stereo parametric equalizer for track inserts.
//!
//! Keep one [`Equalizer`] per signal path, owned by the audio processor. Prepare
//! [`EqSettings`] at the processing sample rate outside the audio callback.
//! Pass the prepared settings to [`Equalizer::set_settings`] between frames or
//! buffers. The same path handles rate changes: prepare settings again at the new
//! rate and submit them when switching rates. When starting a new stream, use
//! [`Equalizer::new`] to start immediately with the desired response and no tail.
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

use std::{f64::consts::TAU, fmt};

use crate::{effects::Stereo, frames, master::volume_gain_f64, ramp::Ramp};

/// The number of independently configurable bands in an equalizer.
pub const BAND_COUNT: usize = 4;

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
    fade_frames: usize,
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
        let mut coefficients = [None; BAND_COUNT];
        for (i, band) in bands.into_iter().enumerate() {
            band.validate(f64::from(rate), i)?;
            if band.gain_db != 0.0 {
                coefficients[i] = Some(Coefficients::for_band(band, f64::from(rate)));
            }
        }
        Ok(Self {
            coefficients,
            fade_frames: frames(0.01, rate),
        })
    }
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
            && !(0.1..=12.0).contains(&q)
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
    fade: Option<Fade>,
    queued: Option<EqSettings>,
}

impl Equalizer {
    /// Starts with the given settings and no audio history.
    pub fn new(settings: EqSettings) -> Self {
        Self {
            sections: settings.coefficients.map(Section::new),
            fade: None,
            queued: None,
        }
    }

    /// Submits prepared settings without allocating or computing coefficients.
    /// Changed bands crossfade over 10 ms at the new settings' rate. Unchanged
    /// bands keep their history. During a fade, only the latest edit is queued.
    pub fn set_settings(&mut self, settings: EqSettings) {
        if let Some(fade) = &self.fade {
            self.queued = (fade.target != settings).then_some(settings);
        } else {
            self.fade = Fade::new(&self.sections, settings);
        }
    }

    /// Processes one stereo frame without allocating or clipping.
    /// Input samples should be finite and have normal audio levels.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the stereo chain carries f32 audio"
    )]
    pub fn process(&mut self, input: Stereo) -> Stereo {
        self.process_frame(input.map(f64::from))
            .map(|sample| sample as f32)
    }

    fn process_frame(&mut self, input: [f64; 2]) -> [f64; 2] {
        if let Some(fade) = &mut self.fade {
            let [mix] = fade
                .blend
                .step()
                .expect("completed fades are removed immediately");
            if mix < 1.0 {
                return fade.process(&mut self.sections, input, mix);
            }
            for (active, next) in self.sections.iter_mut().zip(&mut fade.next) {
                if let Some(next) = next.take() {
                    *active = next;
                }
            }
            self.fade = None;
            if let Some(settings) = self.queued.take() {
                self.set_settings(settings);
            }
        }
        self.sections
            .iter_mut()
            .fold(input, |frame, section| section.process(frame))
    }
}

#[derive(Debug)]
struct Fade {
    target: EqSettings,
    next: [Option<Section>; BAND_COUNT],
    blend: Ramp<1>,
}

impl Fade {
    fn new(active: &[Section; BAND_COUNT], target: EqSettings) -> Option<Self> {
        // Run two stable filters for each edited band. Interpolating the
        // coefficients would put the changing filter inside the feedback loop.
        let next = std::array::from_fn(|i| {
            let coefficients = target.coefficients[i];
            (active[i].coefficients != coefficients).then(|| Section::new(coefficients))
        });
        if next.iter().all(Option::is_none) {
            return None;
        }
        let mut blend = Ramp::new([0.0]);
        blend.set([1.0], target.fade_frames);
        Some(Self {
            target,
            next,
            blend,
        })
    }

    fn process(
        &mut self,
        active: &mut [Section; BAND_COUNT],
        input: [f64; 2],
        mix: f64,
    ) -> [f64; 2] {
        active
            .iter_mut()
            .zip(&mut self.next)
            .fold(input, |input, (old, next)| {
                let dry = old.process(input);
                next.as_mut().map_or(dry, |next| {
                    let wet = next.process(input);
                    std::array::from_fn(|ch| dry[ch] + (wet[ch] - dry[ch]) * mix)
                })
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Coefficients {
    b: [f64; 3],
    a: [f64; 2],
}

impl Coefficients {
    fn normalized(b: [f64; 3], [a0, a1, a2]: [f64; 3]) -> Self {
        Self {
            b: b.map(|b| b / a0),
            a: [a1 / a0, a2 / a0],
        }
    }

    // Audio EQ Cookbook biquads. Use f64 coefficients and state to resolve
    // low frequencies at high rates without rounding the poles onto the unit circle.
    fn for_band(band: EqBand, rate: f64) -> Self {
        let gain = volume_gain_f64(band.gain_db / 2.0);
        let (sin, cos) = (TAU * band.frequency_hz / rate).sin_cos();
        if let EqBandKind::Peak { q } = band.kind {
            let alpha = sin / (2.0 * q);
            return Self::normalized(
                [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
                [1.0 + alpha / gain, -2.0 * cos, 1.0 - alpha / gain],
            );
        }
        Self::shelf(gain, sin, cos, matches!(band.kind, EqBandKind::HighShelf))
    }

    fn shelf(gain: f64, sin: f64, cos: f64, high: bool) -> Self {
        // Reflect a low shelf around half Nyquist to get the high shelf.
        // The cookbook's S = 1 gives the steepest monotone slope.
        let sign = if high { -1.0 } else { 1.0 };
        let cos = sign * cos;
        let plus = gain + 1.0;
        let minus = gain - 1.0;
        let beta = (2.0 * gain).sqrt() * sin;
        let b = plus - minus * cos;
        let a = plus + minus * cos;
        Self::normalized(
            [
                gain * (b + beta),
                sign * 2.0 * gain * (minus - plus * cos),
                gain * (b - beta),
            ],
            [a + beta, sign * -2.0 * (minus + plus * cos), a - beta],
        )
    }
}

#[derive(Debug)]
struct Section {
    coefficients: Option<Coefficients>,
    state: [[f64; 2]; 2],
}

impl Section {
    const fn new(coefficients: Option<Coefficients>) -> Self {
        Self {
            coefficients,
            state: [[0.0; 2]; 2],
        }
    }

    fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        let Some(Coefficients { b, a }) = self.coefficients else {
            return input;
        };
        std::array::from_fn(|ch| {
            let [s1, s2] = self.state[ch];
            let x = input[ch];
            let y = b[0] * x + s1;
            self.state[ch] = [b[1] * x - a[0] * y + s2, b[2] * x - a[1] * y].map(flush_tiny);
            y
        })
    }
}

fn flush_tiny(value: f64) -> f64 {
    // Drop inaudible tails long before they become subnormal.
    if value.abs() < 1e-100 { 0.0 } else { value }
}
