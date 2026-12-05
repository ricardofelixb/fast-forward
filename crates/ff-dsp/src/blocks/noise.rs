#[derive(Clone, Copy, Debug)]
pub(super) struct Noise {
    state: u32,
    pub(super) level: f64,
}

impl Noise {
    pub(super) const fn new(level: f64) -> Self {
        Self { state: 1, level }
    }

    pub(super) const fn seed(&mut self, seed: u32) {
        self.state = if seed == 0 { 1 } else { seed };
    }

    pub(super) fn sample(&mut self, level_mod: f64) -> f64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (2.0 * f64::from(self.state) / f64::from(u32::MAX) - 1.0)
            * (self.level + level_mod).clamp(0.0, 1.0)
    }
}
