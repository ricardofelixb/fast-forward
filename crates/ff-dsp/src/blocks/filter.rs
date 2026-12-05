#[derive(Clone, Copy, Debug)]
pub(super) struct Filter {
    low: f64,
    band: f64,
    pub(super) mode: [f64; 3],
    pub(super) cutoff: f64,
    pub(super) resonance: f64,
    pub(super) keytrack: f64,
    sample_rate: u32,
}

impl Filter {
    pub(super) fn new(
        mode: &str,
        cutoff: f64,
        resonance: f64,
        keytrack: f64,
        sample_rate: u32,
    ) -> Self {
        let mode = match mode {
            "lowpass" => [1.0, 0.0, 0.0],
            "highpass" => [0.0, 1.0, 0.0],
            "bandpass" => [0.0, 0.0, 1.0],
            _ => unreachable!("validated filter mode {mode}"),
        };
        Self {
            low: 0.0,
            band: 0.0,
            mode,
            cutoff,
            resonance,
            keytrack,
            sample_rate,
        }
    }

    pub(super) fn sample(&mut self, midi: u8, input: f64, cutoff_mod: f64, res_mod: f64) -> f64 {
        let shift = (f64::from(midi) - 60.0) * self.keytrack + cutoff_mod;
        let limit = (0.49 * f64::from(self.sample_rate)).clamp(20.0, 20_000.0);
        let hz = (self.cutoff * 2.0_f64.powf(shift / 12.0)).clamp(20.0, limit);
        let g = (std::f64::consts::PI * hz / f64::from(self.sample_rate)).tan();
        let damping = std::f64::consts::SQRT_2 - 1.31 * (self.resonance + res_mod).clamp(0.0, 1.0);
        // Trapezoidal integrators with the feedback equation solved for this sample.
        let band = (self.band + g * (input - self.low)) / (1.0 + g * (g + damping));
        let low = self.low + g * band;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        let [lp, hp, bp] = self.mode;
        low * lp + (input - damping * band - low) * hp + band * bp
    }
}
