use super::Wave;

#[derive(Clone, Copy, Debug)]
pub(super) struct Osc {
    phase: f64,
    pub(super) wave: [f64; 4],
    pub(super) offset: f64,
    pub(super) level: f64,
    sample_rate: u32,
}

impl Osc {
    pub(super) const fn new(wave: Wave, offset: f64, level: f64, sample_rate: u32) -> Self {
        Self {
            phase: 0.0,
            wave: wave.weights(),
            offset,
            level,
            sample_rate,
        }
    }

    pub(super) fn sample(&mut self, midi: u8, pitch: f64, level: f64) -> f64 {
        let semitones = f64::from(midi) - 69.0 + self.offset + pitch;
        let step =
            (440.0 * 2.0_f64.powf(semitones / 12.0) / f64::from(self.sample_rate)).clamp(0.0, 0.49);
        let sample = Wave::mix(self.wave, self.phase, step);
        self.phase = (self.phase + step).fract();
        sample * (self.level + level).clamp(0.0, 1.0)
    }
}
