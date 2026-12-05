use super::Wave;

#[derive(Clone, Copy, Debug)]
pub(super) struct Lfo {
    phase: f64,
    pub(super) wave: [f64; 4],
    pub(super) rate: f64,
    sample_rate: u32,
}

impl Lfo {
    pub(super) const fn new(wave: Wave, rate: f64, sample_rate: u32) -> Self {
        Self {
            phase: 0.0,
            wave: wave.weights(),
            rate,
            sample_rate,
        }
    }

    pub(super) fn sample(&mut self, rate_mod: f64) -> f64 {
        let value = Wave::mix(self.wave, self.phase, 0.0);
        self.phase = (self.phase
            + (self.rate + rate_mod).clamp(0.01, 40.0) / f64::from(self.sample_rate))
        .fract();
        value
    }
}
