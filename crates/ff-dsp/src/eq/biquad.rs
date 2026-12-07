use std::f64::consts::TAU;

use realfft::num_complex::Complex64;

use super::{BAND_COUNT, BAND_SLOTS, BandOrder, EqBand, EqBandKind};
use crate::master::volume_gain_f64;

pub(super) fn preferred_order(bands: [EqBand; BAND_COUNT]) -> BandOrder {
    // Group active bands with identical tunings so inverse sections can fade
    // together. A bypassed band must not influence where active bands run.
    let mut order = BAND_SLOTS;
    order.sort_unstable_by_key(|&slot| {
        let band = bands[usize::from(slot)];
        let group = BAND_SLOTS[..usize::from(slot)]
            .iter()
            .copied()
            .find(|&earlier| {
                let other = bands[usize::from(earlier)];
                band.gain_db != 0.0 && other.gain_db != 0.0 && band.same_tuning(other)
            });
        (group.unwrap_or(slot), slot)
    });
    order
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Coefficients {
    b: [f64; 3],
    a: [f64; 2],
    gain_db: f32,
    cutoff: f32,
    shape: Shape,
}

// The edit metadata is f32. Filtering and response calculations use f64.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    LowShelf,
    Peak(f32),
    HighShelf,
}

impl Coefficients {
    // Audio EQ Cookbook biquads. Use f64 coefficients and state to resolve
    // low frequencies at high rates without rounding the poles onto the unit circle.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the f32 metadata is only used to warm-start live edits"
    )]
    pub(super) fn for_band(band: EqBand, rate: f64) -> Self {
        let cutoff = band.frequency_hz / rate;
        let (sin, cos) = (TAU * band.frequency_hz / rate).sin_cos();
        let gain = volume_gain_f64(band.gain_db / 2.0);
        let (b, [a0, a1, a2]) = if let EqBandKind::Peak { q } = band.kind {
            let alpha = sin / (2.0 * q);
            (
                [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
                [1.0 + alpha / gain, -2.0 * cos, 1.0 - alpha / gain],
            )
        } else {
            Self::shelf(gain, sin, cos, matches!(band.kind, EqBandKind::HighShelf))
        };
        Self {
            b: b.map(|b| b / a0),
            a: [a1 / a0, a2 / a0],
            gain_db: band.gain_db as f32,
            cutoff: cutoff as f32,
            shape: match band.kind {
                EqBandKind::LowShelf => Shape::LowShelf,
                EqBandKind::Peak { q } => Shape::Peak(q as f32),
                EqBandKind::HighShelf => Shape::HighShelf,
            },
        }
    }

    fn response(self, delay: Complex64) -> Complex64 {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        (b0 + delay * (b1 + delay * b2)) / (1.0 + delay * (a1 + delay * a2))
    }

    fn state_response(self, delay: Complex64) -> [Complex64; 2] {
        // For a unit input phasor, y = H and s1 = y - b0. The second
        // register holds b2*x - a2*y from the preceding frame.
        let output = self.response(delay);
        [output - self.b[0], delay * (self.b[2] - self.a[1] * output)]
    }

    fn is_near(self, other: Self) -> bool {
        // A small gain trim can change the Cookbook damping terms by more
        // than 2% without moving the band's centre or changing its Q.
        if self.shape == other.shape
            && self.cutoff.to_bits() == other.cutoff.to_bits()
            && (self.gain_db - other.gain_db).abs() <= 1.0
        {
            return true;
        }
        // Keep warm starts local so a large retune cannot excite a new pole
        // with the old response's history.
        self.bilinear_terms()
            .into_iter()
            .zip(other.bilinear_terms())
            .all(|(old, new)| (old - new).abs() <= 0.02 * old.min(new))
    }

    fn bilinear_terms(self) -> [f64; 6] {
        // Compare in the bilinear basis, where the DC and Nyquist terms are
        // explicit. A tiny change in raw coefficients can still move a pole
        // a long way relative to its distance from DC or Nyquist.
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        [
            b0 + b1 + b2,
            b0 - b2,
            b0 - b1 + b2,
            1.0 + a1 + a2,
            1.0 - a2,
            1.0 - a1 + a2,
        ]
    }

    fn shelf(gain: f64, sin: f64, cos: f64, high: bool) -> ([f64; 3], [f64; 3]) {
        // Reflect a low shelf around half Nyquist to get the high shelf.
        // The cookbook's S = 1 gives the steepest monotone slope.
        let sign = if high { -1.0 } else { 1.0 };
        let cos = sign * cos;
        let plus = gain + 1.0;
        let minus = gain - 1.0;
        let beta = (2.0 * gain).sqrt() * sin;
        let b = plus - minus * cos;
        let a = plus + minus * cos;
        (
            [
                gain * (b + beta),
                sign * 2.0 * gain * (minus - plus * cos),
                gain * (b - beta),
            ],
            [a + beta, sign * -2.0 * (minus + plus * cos), a - beta],
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Section {
    coefficients: Option<Coefficients>,
    state: [[f64; 2]; 2],
}

impl Section {
    pub(super) const fn new(coefficients: Option<Coefficients>) -> Self {
        Self {
            coefficients,
            state: [[0.0; 2]; 2],
        }
    }

    pub(super) fn matches(&self, coefficients: Option<Coefficients>) -> bool {
        self.coefficients == coefficients
    }

    pub(super) fn remap_history(mut self, old: &[Self], new: &[Self]) -> Self {
        let Some(coefficients) = self.coefficients else {
            return self;
        };
        let delay = Complex64::cis(-TAU * f64::from(coefficients.cutoff));
        let response = |path: &[Self]| {
            path.iter()
                .filter_map(|band| band.coefficients)
                .map(|band| band.response(delay))
                .product::<Complex64>()
        };
        let (before, after) = (response(old), response(new));
        if before != after {
            let ratio = after / before;
            let basis = coefficients.state_response(delay);
            self.state = self.state.map(|state| transfer_state(state, basis, ratio));
        }
        self
    }

    pub(super) fn retune(&self, coefficients: Option<Coefficients>) -> Option<Self> {
        match (self.coefficients, coefficients) {
            (Some(old), Some(new)) if old.is_near(new) => Some(Self {
                coefficients,
                state: self.state,
            }),
            // The section itself starts fresh, but near unity it will not
            // materially change the signal driving later sections.
            (Some(band), None) | (None, Some(band)) if band.gain_db.abs() <= 0.01 => {
                Some(Self::new(coefficients))
            }
            _ => None,
        }
    }

    pub(super) fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        let Some(Coefficients { b, a, .. }) = self.coefficients else {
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

fn transfer_state(state: [f64; 2], basis: [Complex64; 2], ratio: Complex64) -> [f64; 2] {
    let [p, q] = basis;
    let determinant = (p.conj() * q).im;
    // Near bypass, the two registers may not resolve both quadratures.
    if determinant.abs() <= f64::EPSILON.sqrt() * p.norm_sqr().max(q.norm_sqr()) {
        return state.map(|value| value * ratio.norm());
    }
    // Solve s1 = Re(p * input), s2 = Re(q * input) for the tone at the
    // band's frequency, apply the new upstream response, then project back.
    let cross = q * state[0] - p * state[1];
    let shifted = Complex64::new(cross.im, cross.re) * ratio / determinant;
    basis.map(|register| (register * shifted).re)
}

fn flush_tiny(value: f64) -> f64 {
    // Drop inaudible tails long before they become subnormal.
    if value.abs() < 1e-100 { 0.0 } else { value }
}
