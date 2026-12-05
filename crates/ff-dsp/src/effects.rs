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
        let number = |name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("each effect setting has a numeric default")
        };
        let processor = match block.kind() {
            BlockKind::Drive => Processor::Drive(number("amount") as f32),
            BlockKind::Delay => Processor::Delay(Delay {
                line: Line::new(number("time"), rate),
                feedback: number("feedback") as f32,
                pending: 0,
            }),
            BlockKind::Reverb => Processor::Reverb(Box::new(Reverb::new(
                number("size"),
                number("damp") as f32,
                rate,
            ))),
            _ => unreachable!("only track blocks construct effects"),
        };
        Self {
            mix: number("mix") as f32,
            processor,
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
}

impl<const N: usize> Line<N> {
    fn new(seconds: f64, rate: u32) -> Self {
        Self {
            buffer: vec![[0.0; N]; frames(seconds, rate).max(1)],
            head: 0,
        }
    }

    fn read(&self) -> [f32; N] {
        self.buffer[self.head]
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
    fn process(&mut self, input: Stereo, mix: f32) -> Stereo {
        let echo = self.line.read();
        let next = std::array::from_fn(|ch| {
            input[ch].clamp(-1.0, 1.0) * (1.0 - self.feedback) + echo[ch] * self.feedback
        });
        self.line.write(next);
        // Do not stop during a quiet gap before an audible repeat.
        self.pending = if next.iter().any(|x| x.abs() * mix >= QUIET) {
            self.line.buffer.len()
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
}

impl Reverb {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "feedback is applied to f32 audio"
    )]
    fn new(size: f64, damp: f32, rate: u32) -> Self {
        let times = [
            [0.0297, 0.0371, 0.0411, 0.0437],
            [0.0313, 0.0353, 0.0397, 0.0479],
        ];
        Self {
            lines: times
                .map(|channel| channel.map(|time| Line::new(time * (0.7 + size * 0.8), rate))),
            filtered: [[0.0; 4]; 2],
            feedback: 0.65 + 0.2 * size as f32,
            damp: 0.9 * damp,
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
