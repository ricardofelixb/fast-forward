use ff_core::Note;

use crate::SAMPLE_RATE;

const ATTACK: usize = 240;
const DECAY: usize = 4_800;
pub(crate) const RELEASE: usize = 7_200;
const SUSTAIN: f32 = 0.7;
const VOICE_GAIN: f32 = 0.251_188_64; // -12 dB

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Voice {
    osc: Osc,
    env: Env,
    gain: f32,
}

impl Voice {
    pub(crate) fn new(note: &Note, start: usize, end: usize) -> Self {
        let semitones = f32::from(note.pitch().midi()) - 69.0;
        let hz = 440.0 * 2.0_f32.powf(semitones / 12.0);
        Self {
            osc: Osc {
                phase: 0.0,
                step: hz / SAMPLE_RATE as f32,
            },
            env: Env { start, end },
            gain: f32::from(note.vel()) / 127.0 * VOICE_GAIN,
        }
    }

    pub(crate) fn sample(&mut self, frame: usize) -> f32 {
        if self.gain <= 0.0 || frame >= self.env.end.saturating_add(RELEASE) {
            return 0.0;
        }
        self.osc.sample() * self.env.level(frame) * self.gain
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Osc {
    phase: f32,
    step: f32,
}

impl Osc {
    fn sample(&mut self) -> f32 {
        let phase = self.phase;
        let step = self.step;
        // Smooth the discontinuity on each side of the phase wrap.
        let correction = if phase < step {
            let x = phase / step;
            x + x - x * x - 1.0
        } else if phase > 1.0 - step {
            let x = (phase - 1.0) / step;
            x * x + x + x + 1.0
        } else {
            0.0
        };
        self.phase = (phase + step).fract();
        2.0 * phase - 1.0 - correction
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Env {
    start: usize,
    end: usize,
}

impl Env {
    fn level(self, frame: usize) -> f32 {
        if frame < self.end {
            Self::held(frame - self.start)
        } else {
            let remaining = 1.0 - (frame - self.end) as f32 / RELEASE as f32;
            Self::held(self.end - self.start) * remaining
        }
    }

    fn held(age: usize) -> f32 {
        if age < ATTACK {
            age as f32 / ATTACK as f32
        } else if age < ATTACK + DECAY {
            1.0 - (1.0 - SUSTAIN) * (age - ATTACK) as f32 / DECAY as f32
        } else {
            SUSTAIN
        }
    }
}
