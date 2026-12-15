/// A linear frame-by-frame transition between control values.
#[derive(Debug)]
pub struct Ramp<const N: usize> {
    pub(crate) value: [f64; N],
    target: [f64; N],
    left: usize,
}

impl<const N: usize> Ramp<N> {
    /// Starts at `value`, with no transition in progress.
    pub const fn new(value: [f64; N]) -> Self {
        Self {
            value,
            target: value,
            left: 0,
        }
    }

    /// Returns the current values without advancing the transition.
    pub const fn current(&self) -> [f64; N] {
        self.value
    }

    /// Starts a transition from the current value to `target` over `frames`.
    pub fn set(&mut self, target: [f64; N], frames: usize) {
        self.target = target;
        self.left = frames.max(1);
    }

    /// Advances one frame, or returns `None` if the transition has finished.
    pub fn step(&mut self) -> Option<[f64; N]> {
        if self.left == 0 {
            return None;
        }
        if self.left == 1 {
            self.value = self.target;
        } else {
            for (value, target) in self.value.iter_mut().zip(self.target) {
                *value += (target - *value) / self.left as f64;
            }
        }
        self.left -= 1;
        Some(self.value)
    }
}
