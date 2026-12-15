use std::f64::consts::TAU;

use super::{EqBand, EqBandKind};
use crate::master::volume_gain_f64;

/// Fourth-order Butterworth pole Qs, ordered from least to most resonant.
pub(crate) const BUTTERWORTH_4_Q: [f64; 2] = [0.541_196_10, 1.306_562_96];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Coefficients {
    b: [f64; 3],
    a: [f64; 2],
}

impl Coefficients {
    pub(super) fn response_db(self, sin: f64, cos: f64) -> f64 {
        // Multiplying both polynomials by z leaves their magnitude ratio unchanged.
        let power = |[first, middle, last]: [f64; 3]| {
            let re = middle + (first + last) * cos;
            let im = (first - last) * sin;
            re * re + im * im
        };
        10.0 * (power(self.b) / power([1.0, self.a[0], self.a[1]])).log10()
    }

    // Audio EQ Cookbook biquads. Use f64 coefficients and state to resolve
    // low frequencies at high rates without rounding the poles onto the unit circle.
    pub(super) fn for_band(band: EqBand, rate: f64) -> Self {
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
        }
    }

    pub(crate) fn butterworth(hz: f64, rate: f64, highpass: bool) -> Self {
        Self::pass_with_factor(hz, rate, std::f64::consts::FRAC_1_SQRT_2, highpass)
    }

    pub(crate) fn pass(hz: f64, rate: f64, q: f64, highpass: bool) -> Self {
        Self::pass_with_factor(hz, rate, (2.0 * q).recip(), highpass)
    }

    fn pass_with_factor(hz: f64, rate: f64, factor: f64, highpass: bool) -> Self {
        let (sin, cos) = (TAU * hz / rate).sin_cos();
        let alpha = sin * factor;
        let sign = if highpass { -1.0 } else { 1.0 };
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - sign * cos) / (2.0 * a0);
        Self {
            b: [b0, 2.0 * sign * b0, b0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
        }
    }

    pub(super) fn pole_radius(self) -> f64 {
        let [a1, a2] = self.a;
        let discriminant = a1 * a1 - 4.0 * a2;
        if discriminant < 0.0 {
            a2.sqrt()
        } else {
            a1.abs().midpoint(discriminant.sqrt())
        }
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
pub(crate) struct Section {
    coefficients: Option<Coefficients>,
    state: [[f64; 2]; 2],
}

impl Section {
    pub(crate) const fn new(coefficients: Option<Coefficients>) -> Self {
        Self {
            coefficients,
            state: [[0.0; 2]; 2],
        }
    }

    pub(super) fn set_coefficients(&mut self, coefficients: Coefficients) {
        self.coefficients = Some(coefficients);
    }

    pub(crate) fn process(&mut self, input: [f64; 2]) -> [f64; 2] {
        let Some(coefficients) = self.coefficients else {
            return input;
        };
        std::array::from_fn(|ch| self.step(ch, input[ch], coefficients))
    }

    pub(crate) fn process_mono(&mut self, input: f64) -> f64 {
        match self.coefficients {
            Some(coefficients) => self.step(0, input, coefficients),
            None => input,
        }
    }

    fn step(&mut self, ch: usize, x: f64, Coefficients { b, a }: Coefficients) -> f64 {
        let [s1, s2] = self.state[ch];
        let y = b[0] * x + s1;
        self.state[ch] = [b[1] * x - a[0] * y + s2, b[2] * x - a[1] * y].map(flush_tiny);
        y
    }
}

fn flush_tiny(value: f64) -> f64 {
    // Drop inaudible tails long before they become subnormal.
    if value.abs() < 1e-100 { 0.0 } else { value }
}
