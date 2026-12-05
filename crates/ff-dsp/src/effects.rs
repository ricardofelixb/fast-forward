use ff_core::{Block, BlockKind};

use crate::frames;

pub(crate) const QUIET: f32 = 0.000_031_622_777; // -90 dBFS
const CEILING: f32 = 1.0 - f32::EPSILON;
pub(crate) type Stereo = [f32; 2];

#[derive(Debug)]
pub(crate) struct Effect {
    mix: f32,
    processor: Processor,
}

#[derive(Debug)]
enum Processor {
    Drive(f32),
    Delay(Delay),
    Reverb(Box<Reverb>),
}

impl Effect {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "effect settings are applied to f32 audio"
    )]
    pub(crate) fn new(block: &Block, rate: u32) -> Self {
        let [mix, a, b] = Self::settings(block, rate);
        let processor = match block.kind() {
            BlockKind::Drive => Processor::Drive(a as f32),
            BlockKind::Delay => Processor::Delay(Delay {
                line: Line::new(a, frames(2.0, rate)),
                feedback: b as f32,
                pending: 0,
            }),
            BlockKind::Reverb => Processor::Reverb(Box::new(Reverb::new(a, b as f32, rate))),
            _ => unreachable!("only track blocks construct effects"),
        };
        Self {
            mix: mix as f32,
            processor,
        }
    }

    pub(crate) fn settings(block: &Block, rate: u32) -> [f64; 3] {
        let number = |name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("each effect setting has a numeric default")
        };
        let [a, b] = match block.kind() {
            BlockKind::Drive => [number("amount"), 0.0],
            BlockKind::Delay => [
                frames(number("time"), rate).max(1) as f64,
                number("feedback"),
            ],
            BlockKind::Reverb => [number("size"), number("damp")],
            _ => unreachable!("only track blocks have effect settings"),
        };
        [number("mix"), a, b]
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the effect mix and feedback are f32"
    )]
    pub(crate) fn configure(&mut self, [mix, a, b]: [f64; 3]) {
        self.mix = mix as f32;
        match &mut self.processor {
            Processor::Drive(amount) => *amount = a as f32,
            Processor::Delay(delay) => {
                delay.line.delay = a;
                delay.feedback = b as f32;
            }
            Processor::Reverb(reverb) => reverb.configure(a, b as f32),
        }
    }

    pub(crate) fn process(&mut self, dry: Stereo) -> Stereo {
        if self.mix == 0.0 {
            return dry;
        }
        let wet = match &mut self.processor {
            // Compensate the loss in level while keeping small-signal gain below 3 dB.
            Processor::Drive(amount) => dry.map(|x| {
                let x = x.clamp(-1.0, 1.0);
                x * (1.0 + 0.4 * *amount) / (1.0 + 2.0 * *amount * x * x).sqrt()
            }),
            Processor::Delay(delay) => delay.process(dry, self.mix),
            Processor::Reverb(reverb) => reverb.process(dry),
        };
        std::array::from_fn(|ch| {
            (dry[ch] * (1.0 - self.mix) + wet[ch] * self.mix).clamp(-CEILING, CEILING)
        })
    }

    pub(crate) fn pending(&self) -> bool {
        matches!(&self.processor, Processor::Delay(delay) if delay.pending > 0)
    }
}

#[derive(Debug)]
struct Line<const N: usize> {
    buffer: Vec<[f32; N]>,
    head: usize,
    delay: f64,
}

impl<const N: usize> Line<N> {
    fn new(delay: f64, capacity: usize) -> Self {
        Self {
            buffer: vec![[0.0; N]; capacity.max(1) + 1],
            head: 0,
            delay,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated delay fits the preallocated line"
    )]
    fn read(&self) -> [f32; N] {
        let len = self.buffer.len();
        let index = (self.head + len - self.delay as usize) % len;
        let sample = self.buffer[index];
        let fraction = self.delay.fract() as f32;
        if fraction == 0.0 {
            return sample;
        }
        let older = self.buffer[(index + len - 1) % len];
        std::array::from_fn(|ch| sample[ch] + (older[ch] - sample[ch]) * fraction)
    }

    fn write(&mut self, frame: [f32; N]) {
        self.buffer[self.head] = frame;
        self.head = (self.head + 1) % self.buffer.len();
    }
}

#[derive(Debug)]
struct Delay {
    line: Line<2>,
    feedback: f32,
    pending: usize,
}

impl Delay {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated delay fits the preallocated line"
    )]
    fn process(&mut self, input: Stereo, mix: f32) -> Stereo {
        let echo = self.line.read();
        let next = std::array::from_fn(|ch| {
            input[ch].clamp(-1.0, 1.0) * (1.0 - self.feedback) + echo[ch] * self.feedback
        });
        self.line.write(next);
        // Do not stop during a quiet gap before an audible repeat.
        self.pending = if next.iter().any(|x| x.abs() * mix >= QUIET) {
            self.line.delay.ceil() as usize
        } else {
            self.pending.saturating_sub(1)
        };
        echo
    }
}

#[derive(Debug)]
struct Reverb {
    lines: [[Line<1>; 4]; 2],
    filtered: [[f32; 4]; 2],
    feedback: f32,
    damp: f32,
    rate: u32,
}

impl Reverb {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "feedback is applied to f32 audio"
    )]
    fn new(size: f64, damp: f32, rate: u32) -> Self {
        Self {
            lines: Self::TIMES.map(|channel| {
                channel.map(|time| {
                    Line::new(
                        frames(time * (0.7 + size * 0.8), rate).max(1) as f64,
                        frames(time * 1.5, rate) + 1,
                    )
                })
            }),
            filtered: [[0.0; 4]; 2],
            feedback: 0.65 + 0.2 * size as f32,
            damp: 0.9 * damp,
            rate,
        }
    }

    const TIMES: [[f64; 4]; 2] = [
        [0.0297, 0.0371, 0.0411, 0.0437],
        [0.0313, 0.0353, 0.0397, 0.0479],
    ];

    #[expect(clippy::cast_possible_truncation, reason = "effect feedback is f32")]
    fn configure(&mut self, size: f64, damp: f32) {
        let size_changed = self.feedback.to_bits() != (0.65 + 0.2 * size as f32).to_bits();
        self.feedback = 0.65 + 0.2 * size as f32;
        self.damp = 0.9 * damp;
        if size_changed {
            for (channel, times) in self.lines.iter_mut().zip(Self::TIMES) {
                for (line, time) in channel.iter_mut().zip(times) {
                    line.delay = (time * (0.7 + size * 0.8) * f64::from(self.rate)).max(1.0);
                }
            }
        }
    }

    fn process(&mut self, input: Stereo) -> Stereo {
        std::array::from_fn(|ch| {
            // Parallel combs with different lengths on each side. Low-pass the
            // feedback to absorb highs on each reflection, as room surfaces do.
            let input = input[ch].clamp(-1.0, 1.0) * (1.0 - self.feedback);
            let wet: f32 = self.lines[ch]
                .iter_mut()
                .zip(&mut self.filtered[ch])
                .map(|(line, low)| {
                    let [echo] = line.read();
                    *low = echo * (1.0 - self.damp) + *low * self.damp;
                    line.write([input + self.feedback * *low]);
                    echo
                })
                .sum();
            wet * 0.25
        })
    }
}
