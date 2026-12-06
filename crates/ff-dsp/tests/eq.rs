//! Tone and live-update tests for the stereo insert equalizer.

use ff_dsp::eq::{EqSettings, Equalizer};

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

#[test]
fn flat_eq_passes_stereo_samples_bit_for_bit() {
    for rate in RATES {
        let mut eq = Equalizer::new(EqSettings::flat(rate).unwrap());
        for input in [[1.5, -0.25], [0.125, 0.75], [-0.0_f32, 0.0], [0.0; 2]] {
            assert_eq!(eq.process(input).map(f32::to_bits), input.map(f32::to_bits));
        }
    }
}
