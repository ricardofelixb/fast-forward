use super::NoteFrame;
use crate::frames;

#[derive(Clone, Copy, Debug)]
pub(super) struct Env {
    attack: usize,
    decay: usize,
    sustain: f64,
    pub(super) release: usize,
    velocity: f64,
}

impl Env {
    pub(super) fn new(attack: f64, decay: f64, sustain: f64, release: f64, velocity: f64) -> Self {
        Self {
            attack: frames(attack, crate::SAMPLE_RATE),
            decay: frames(decay, crate::SAMPLE_RATE),
            sustain,
            release: frames(release, crate::SAMPLE_RATE),
            velocity,
        }
    }

    pub(super) fn sample(self, note: NoteFrame) -> f64 {
        let age = note.age.min(note.held);
        let level = if age < self.attack {
            age as f64 / self.attack as f64
        } else if age < self.attack + self.decay {
            1.0 - (1.0 - self.sustain) * (age - self.attack) as f64 / self.decay as f64
        } else {
            self.sustain
        };
        let release =
            1.0 - note.age.saturating_sub(note.held).min(self.release) as f64 / self.release as f64;
        level * release * (1.0 - self.velocity * (1.0 - f64::from(note.velocity)))
    }
}
