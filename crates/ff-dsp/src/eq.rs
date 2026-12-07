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

mod biquad;

use std::fmt;

use biquad::{Coefficients, Section, preferred_order};

use crate::{effects::Stereo, frames, ramp::Ramp};

/// The number of independently configurable bands in an equalizer.
pub const BAND_COUNT: usize = 4;

type BandOrder = [u8; BAND_COUNT];
const BAND_SLOTS: BandOrder = [0, 1, 2, 3];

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
    preferred_order: BandOrder,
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
    /// Initially, active bands with identical shape, frequency and Q run next
    /// to each other. Live edits append newly enabled bands after running bands.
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
        Ok(Self {
            coefficients: bands
                .map(|band| (band.gain_db != 0.0).then(|| Coefficients::for_band(band, rate_hz))),
            preferred_order: preferred_order(bands),
            fade_frames: frames(0.01, rate),
        })
    }
}

impl EqBand {
    fn same_tuning(self, other: Self) -> bool {
        self.frequency_hz.to_bits() == other.frequency_hz.to_bits()
            && match (self.kind, other.kind) {
                (EqBandKind::LowShelf, EqBandKind::LowShelf)
                | (EqBandKind::HighShelf, EqBandKind::HighShelf) => true,
                (EqBandKind::Peak { q }, EqBandKind::Peak { q: other_q }) => {
                    q.to_bits() == other_q.to_bits()
                }
                _ => false,
            }
    }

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
    order: BandOrder,
    fade: Option<Fade>,
    queued: Option<EqSettings>,
}

impl Equalizer {
    /// Starts with the given settings and no audio history.
    pub fn new(settings: EqSettings) -> Self {
        Self {
            sections: settings
                .preferred_order
                .map(|slot| Section::new(settings.coefficients[usize::from(slot)])),
            order: settings.preferred_order,
            fade: None,
            queued: None,
        }
    }

    /// Submits prepared settings without allocating or computing coefficients.
    /// The old and new paths crossfade over 10 ms at the new settings' rate.
    /// An unchanged tail runs on the blended signal without restarting. Before
    /// it, an unchanged band keeps its history even if it moves across bypassed
    /// slots. The transfer estimates upstream gain and phase at the band's
    /// frequency. Nearby retunes keep history only where the input path is
    /// compatible. Only the latest edit is queued.
    pub fn set_settings(&mut self, settings: EqSettings) {
        if let Some(fade) = &self.fade {
            self.queued = (fade.target != settings).then_some(settings);
        } else {
            self.fade = Fade::new(&mut self.sections, &mut self.order, settings);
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
            self.sections = fade.next;
            self.order = fade.order;
            self.fade = None;
            let output = process_cascade(&mut self.sections, input);
            if let Some(settings) = self.queued.take() {
                self.set_settings(settings);
            }
            return output;
        }
        process_cascade(&mut self.sections, input)
    }
}

fn process_cascade(sections: &mut [Section], input: [f64; 2]) -> [f64; 2] {
    sections
        .iter_mut()
        .fold(input, |frame, section| section.process(frame))
}

#[derive(Debug)]
struct Fade {
    target: EqSettings,
    next: [Section; BAND_COUNT],
    order: BandOrder,
    old_prefix: usize,
    new_prefix: usize,
    blend: Ramp<1>,
}

impl Fade {
    fn new(
        active: &mut [Section; BAND_COUNT],
        current: &mut BandOrder,
        target: EqSettings,
    ) -> Option<Self> {
        let order = Self::edit_order(active, *current, &target);
        let coefficients = order.map(|slot| target.coefficients[usize::from(slot)]);
        let mut next = coefficients.map(Section::new);
        let (old_prefix, new_prefix) = Self::share_tail(active, &mut next, &coefficients);
        if old_prefix == 0 && new_prefix == 0 {
            *active = next;
            *current = order;
            return None;
        }
        Self::seed_prefix(
            active,
            *current,
            &mut next[..new_prefix],
            order,
            &coefficients,
        );
        let mut blend = Ramp::new([0.0]);
        blend.set([1.0], target.fade_frames);
        Some(Self {
            target,
            next,
            order,
            old_prefix,
            new_prefix,
            blend,
        })
    }

    fn edit_order(
        active: &[Section; BAND_COUNT],
        current: BandOrder,
        target: &EqSettings,
    ) -> BandOrder {
        let mut running = [false; BAND_COUNT];
        for (slot, section) in current.into_iter().zip(active) {
            running[usize::from(slot)] = !section.matches(None);
        }
        let was_running = |slot: u8| running[usize::from(slot)];
        if !BAND_SLOTS
            .into_iter()
            .any(|slot| target.coefficients[usize::from(slot)].is_some() && !was_running(slot))
        {
            return current;
        }
        // Inserting a cold filter before a running one changes its input phase
        // and invalidates its history. Append new filters as one block instead.
        let mut slots = current.into_iter().filter(|&slot| was_running(slot)).chain(
            target
                .preferred_order
                .into_iter()
                .filter(|&slot| !was_running(slot)),
        );
        std::array::from_fn(|_| slots.next().expect("both orders contain every band slot"))
    }

    fn share_tail(
        active: &[Section; BAND_COUNT],
        next: &mut [Section; BAND_COUNT],
        coefficients: &[Option<Coefficients>; BAND_COUNT],
    ) -> (usize, usize) {
        // Grouping can move a band across empty slots without changing the
        // tail of the signal path. Match the filters, not the empty slots.
        let mut old = active
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, s)| !s.matches(None));
        let mut new = coefficients
            .iter()
            .copied()
            .enumerate()
            .rev()
            .filter(|(_, c)| c.is_some());
        loop {
            let (old, new) = (old.next(), new.next());
            if let (Some((_, section)), Some((i, coefficients))) = (old, new)
                && section.matches(coefficients)
            {
                next[i] = *section;
            } else {
                return (old.map_or(0, |(i, _)| i + 1), new.map_or(0, |(i, _)| i + 1));
            }
        }
    }

    fn seed_prefix(
        active: &[Section; BAND_COUNT],
        current: BandOrder,
        next: &mut [Section],
        order: BandOrder,
        target: &[Option<Coefficients>; BAND_COUNT],
    ) {
        for (i, &slot) in order[..next.len()].iter().enumerate() {
            let old_index = current
                .iter()
                .position(|&old| old == slot)
                .expect("both orders contain every band slot");
            let old = &active[old_index];
            let coefficients = target[i];
            if old.matches(coefficients) {
                next[i] = old.remap_history(&active[..old_index], &next[..i]);
            } else if let Some(section) = old.retune(coefficients)
                && Self::compatible_input(
                    &current[..old_index],
                    &active[..old_index],
                    &order[..i],
                    &target[..i],
                )
            {
                next[i] = section;
            }
        }
    }

    fn compatible_input(
        old_order: &[u8],
        old: &[Section],
        new_order: &[u8],
        new: &[Option<Coefficients>],
    ) -> bool {
        // A slot absent from a prefix contributes the same as a bypassed band.
        BAND_SLOTS.into_iter().all(|slot| {
            let previous = old_order
                .iter()
                .position(|&id| id == slot)
                .map_or(Section::new(None), |i| old[i]);
            let target = new_order
                .iter()
                .position(|&id| id == slot)
                .and_then(|i| new[i]);
            previous.matches(target) || previous.retune(target).is_some()
        })
    }

    fn process(
        &mut self,
        active: &mut [Section; BAND_COUNT],
        input: [f64; 2],
        mix: f64,
    ) -> [f64; 2] {
        // Mix after all the edited bands so reciprocal pairs keep cancelling.
        // Run the common tail once, keeping its history across the fade.
        let (new, tail) = self.next.split_at_mut(self.new_prefix);
        let old = process_cascade(&mut active[..self.old_prefix], input);
        let new = process_cascade(new, input);
        let blended = std::array::from_fn(|ch| old[ch] + (new[ch] - old[ch]) * mix);
        process_cascade(tail, blended)
    }
}
