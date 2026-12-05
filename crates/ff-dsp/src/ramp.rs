#[derive(Debug)]
pub(crate) struct Ramp<const N: usize> {
    pub(crate) value: [f64; N],
    target: [f64; N],
    left: usize,
}

impl<const N: usize> Ramp<N> {
    pub(crate) fn new(value: [f64; N]) -> Self {
        Self {
            value,
            target: value,
            left: 0,
        }
    }

    pub(crate) fn set(&mut self, target: [f64; N], frames: usize) {
        self.target = target;
        self.left = frames.max(1);
    }

    pub(crate) fn step(&mut self) -> Option<[f64; N]> {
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
