use std::sync::Arc;

use crate::Pcm;

#[derive(Clone, Copy, Debug)]
pub(super) struct Sampler {
    pub(super) key: f64,
    pub(super) drum: f64,
    index: Option<usize>,
    rate_ratio: f64,
    position: f64,
    semitones: f64,
    step: f64,
}

impl Sampler {
    pub(super) fn new(key: f64, drum: bool, rate: u32, binding: Option<(usize, u32)>) -> Self {
        let rate_ratio = binding.map_or(1.0, |(_, source)| f64::from(source) / f64::from(rate));
        Self {
            key,
            drum: f64::from(drum),
            index: binding.map(|(index, _)| index),
            rate_ratio,
            position: 0.0,
            semitones: 0.0,
            step: rate_ratio,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "playback position starts at zero and only moves forward"
    )]
    pub(super) fn sample(&mut self, midi: u8, samples: &[Arc<Pcm>]) -> f64 {
        let index = self.position as usize;
        let Some(pcm) = self.index.and_then(|i| samples.get(i)) else {
            return 0.0;
        };
        let mono = |[l, r]: [f32; 2]| f64::midpoint(f64::from(l), f64::from(r));
        let Some(current) = pcm.frames.get(index).copied().map(mono) else {
            return 0.0;
        };
        let next = pcm.frames.get(index + 1).copied().map_or(0.0, mono);
        let value = (next - current).mul_add(self.position.fract(), current);
        // Recalculate only on note-on or while the key is changing.
        let semitones = f64::from(midi) - self.key;
        if semitones.to_bits() != self.semitones.to_bits() {
            self.semitones = semitones;
            self.step = self.rate_ratio * (semitones / 12.0).exp2();
        }
        self.position += self.step;
        value
    }
}
