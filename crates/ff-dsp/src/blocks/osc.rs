use super::Wave;

// Stagger note-on phases without random state or a linear phase ramp that can
// line up again as soon as the evenly spaced pitches beat against one another.
const START_PHASES: [f64; 7] = [0.0, 0.5, 0.25, 0.75, 0.125, 0.625, 0.375];

#[derive(Clone, Copy, Debug)]
pub(super) struct Osc {
    copies: [(f64, f64); START_PHASES.len()], // (phase, frequency ratio)
    count: usize,
    gain: f64,
    pub(super) wave: [f64; 4],
    pub(super) offset: f64,
    pub(super) level: f64,
    sample_rate: u32,
}

impl Osc {
    pub(super) fn new(
        wave: Wave,
        offset: f64,
        level: f64,
        sample_rate: u32,
        unison: Option<(u8, f64)>,
    ) -> Self {
        let mut copies = [(0.0, 1.0); START_PHASES.len()];
        let mut count = 1;
        let mut gain = 1.0;
        if let Some((voices, spread)) = unison {
            count = usize::from(voices);
            gain = f64::from(voices).sqrt().recip();
            for (i, (copy, phase)) in copies[..count].iter_mut().zip(START_PHASES).enumerate() {
                let cents = spread * (i as f64 / f64::from(voices - 1) - 0.5);
                *copy = (phase, 2.0_f64.powf(cents / 1200.0));
            }
        }
        Self {
            copies,
            count,
            gain,
            wave: wave.weights(),
            offset,
            level,
            sample_rate,
        }
    }

    pub(super) fn sample(&mut self, midi: u8, pitch: f64, level: f64) -> f64 {
        let semitones = f64::from(midi) - 69.0 + self.offset + pitch;
        let step = 440.0 * 2.0_f64.powf(semitones / 12.0) / f64::from(self.sample_rate);
        let sample = if self.count == 1 {
            advance(self.wave, &mut self.copies[0].0, step.clamp(0.0, 0.49))
        } else {
            let sum = self.copies[..self.count]
                .iter_mut()
                .map(|(phase, ratio)| advance(self.wave, phase, (step * *ratio).clamp(0.0, 0.49)))
                .sum::<f64>();
            soften_peak(sum * self.gain)
        };
        sample * (self.level + level).clamp(0.0, 1.0)
    }
}

// Equal-power gain retains RMS. Give aligned copies some headroom
// but bend peaks above the knee toward 1.325 rather than clipping.
fn soften_peak(sample: f64) -> f64 {
    const KNEE: f64 = 1.2;
    let excess = sample.abs() - KNEE;
    if excess > 0.0 {
        sample.signum() * (KNEE + excess / (1.0 + 8.0 * excess))
    } else {
        sample
    }
}

fn advance(wave: [f64; 4], phase: &mut f64, step: f64) -> f64 {
    let sample = Wave::mix(wave, *phase, step);
    *phase = (*phase + step).fract();
    sample
}
