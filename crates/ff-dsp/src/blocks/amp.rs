#[derive(Clone, Copy, Debug)]
pub(super) struct Amp(pub(super) f64);

impl Amp {
    pub(super) fn sample(self, input: f64, cv: f64, gain: f64) -> f64 {
        input * cv * (self.0 + gain).clamp(0.0, 2.0)
    }
}
