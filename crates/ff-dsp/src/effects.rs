use std::f64::consts::{FRAC_PI_2, TAU};

use ff_core::{Block, BlockKind};

use crate::{
    automation::{AutomationFrame, BlockLanes},
    frames,
    ramp::Ramp,
};

pub(crate) const QUIET: f32 = 0.000_031_622_777; // -90 dBFS
const CEILING: f32 = 1.0 - f32::EPSILON;
pub(crate) type Stereo = [f32; 2];

#[derive(Debug)]
pub(crate) struct Effect {
    kind: BlockKind,
    rate: u32,
    mix: f32,
    processor: Processor,
    settings: Ramp<4>,
}

#[derive(Debug)]
enum Processor {
    Drive(f32),
    Delay(Delay),
    Reverb(Box<Reverb>),
    Chorus(Chorus),
}

impl Effect {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "effect settings are applied to f32 audio"
    )]
    pub(crate) fn new(block: &Block, rate: u32) -> Self {
        let [mix, a, b, spread] = Self::settings(block, rate);
        let processor = match block.kind() {
            BlockKind::Drive => Processor::Drive(a as f32),
            BlockKind::Delay => Processor::Delay(Delay {
                line: Line::new(a, frames(2.0, rate)),
                feedback: b as f32,
                spread,
                pending: 0,
            }),
            BlockKind::Reverb => Processor::Reverb(Box::new(Reverb::new(a, b as f32, rate))),
            BlockKind::Chorus => Processor::Chorus(Chorus::new(a, b, rate)),
            _ => unreachable!("only track blocks construct effects"),
        };
        Self {
            kind: block.kind(),
            rate,
            mix: mix as f32,
            processor,
            settings: Ramp::new([mix, a, b, spread]),
        }
    }

    pub(crate) fn settings(block: &Block, rate: u32) -> [f64; 4] {
        let number = |name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("each effect setting has a numeric default")
        };
        let [a, b, spread] = match block.kind() {
            BlockKind::Drive => [number("amount"), 0.0, 0.0],
            BlockKind::Delay => [
                frames(number("time"), rate).max(1) as f64,
                number("feedback"),
                number("spread"),
            ],
            BlockKind::Reverb => [number("size"), number("damp"), 0.0],
            BlockKind::Chorus => [
                TAU * number("rate") / f64::from(rate),
                number("depth") * f64::from(rate) / 1_000.0,
                0.0,
            ],
            _ => unreachable!("only track blocks have effect settings"),
        };
        [number("mix"), a, b, spread]
    }

    pub(crate) fn configure(&mut self, settings: [f64; 4], frames: usize) {
        self.settings.set(settings, frames);
        if let Processor::Reverb(reverb) = &mut self.processor {
            reverb.resize(settings[1], frames);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the effect mix and feedback are f32"
    )]
    fn apply(&mut self, [mix, a, b, spread]: [f64; 4]) {
        self.mix = mix as f32;
        match &mut self.processor {
            Processor::Drive(amount) => *amount = a as f32,
            Processor::Delay(delay) => {
                delay.line.delay = a;
                delay.feedback = b as f32;
                delay.spread = spread;
            }
            Processor::Reverb(reverb) => {
                reverb.feedback = 0.65 + 0.2 * a as f32;
                reverb.damp = 0.9 * b as f32;
            }
            Processor::Chorus(chorus) => {
                chorus.step = a;
                chorus.depth = b;
            }
        }
    }

    pub(crate) fn process(
        &mut self,
        dry: Stereo,
        lanes: &BlockLanes,
        time: Option<AutomationFrame>,
    ) -> Stereo {
        self.settings.step();
        let mut settings = self.settings.value;
        if let Some(time) = time.filter(|_| !lanes.is_empty()) {
            let controls = match self.kind {
                BlockKind::Drive => ["mix", "amount", "", ""],
                BlockKind::Delay => ["mix", "time", "feedback", "spread"],
                BlockKind::Reverb => ["mix", "", "damp", ""],
                BlockKind::Chorus => ["mix", "rate", "depth", ""],
                _ => unreachable!("only track blocks construct effects"),
            };
            for (setting, name) in settings.iter_mut().zip(controls) {
                if let Some(value) = lanes.value(name, time) {
                    *setting = match name {
                        "time" => (value * f64::from(self.rate)).max(1.0),
                        "rate" => TAU * value / f64::from(self.rate),
                        "depth" => value * f64::from(self.rate) / 1_000.0,
                        _ => value,
                    };
                }
            }
        }
        self.apply(settings);
        if self.mix == 0.0 {
            if let Processor::Reverb(reverb) = &mut self.processor {
                reverb.step_resize();
            }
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
            Processor::Chorus(chorus) => chorus.process(dry),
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
    fn read(&self, delay: f64) -> [f32; N] {
        let len = self.buffer.len();
        let index = (self.head + len - delay as usize) % len;
        let sample = self.buffer[index];
        let fraction = delay.fract() as f32;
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
    spread: f64,
    pending: usize,
}

impl Delay {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated delay fits the preallocated line"
    )]
    fn process(&mut self, input: Stereo, mix: f32) -> Stereo {
        let mut echo = self.line.read(self.line.delay);
        if self.spread > 0.0 {
            let right_delay = (self.line.delay * (1.0 - 0.5 * self.spread)).max(1.0);
            echo[1] = self.line.read(right_delay)[1];
        }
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
struct Chorus {
    line: Line<2>,
    phase: f64,
    step: f64,
    depth: f64,
}

impl Chorus {
    fn new(step: f64, depth: f64, rate: u32) -> Self {
        // A 12 ms center leaves room for the full 8 ms excursion on either side.
        Self {
            line: Line::new(0.012 * f64::from(rate), frames(0.020, rate) + 1),
            phase: 0.0,
            step,
            depth,
        }
    }

    fn process(&mut self, input: Stereo) -> Stereo {
        let wet = [self.phase, self.phase + FRAC_PI_2].map(|phase| {
            self.line
                .read((self.line.delay + self.depth * phase.sin()).max(1.0))
        });
        self.line.write(input);
        self.phase = (self.phase + self.step) % TAU;
        [wet[0][0], wet[1][1]]
    }
}

#[derive(Debug)]
struct Reverb {
    lines: [[Line<1>; 4]; 2],
    filtered: [[f32; 4]; 2],
    feedback: f32,
    damp: f32,
    rate: u32,
    size: f64,
    resize: Option<Resize>,
    queued_size: Option<(f64, usize)>,
}

#[derive(Debug)]
struct Resize {
    delays: [[f64; 4]; 2],
    blend: Ramp<1>,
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
                    Line::new(Self::delay(time, size, rate), frames(time * 1.5, rate) + 1)
                })
            }),
            filtered: [[0.0; 4]; 2],
            feedback: 0.65 + 0.2 * size as f32,
            damp: 0.9 * damp,
            rate,
            size,
            resize: None,
            queued_size: None,
        }
    }

    const TIMES: [[f64; 4]; 2] = [
        [0.0297, 0.0371, 0.0411, 0.0437],
        [0.0313, 0.0353, 0.0397, 0.0479],
    ];

    fn delay(time: f64, size: f64, rate: u32) -> f64 {
        frames(time * (0.7 + size * 0.8), rate).max(1) as f64
    }

    fn resize(&mut self, size: f64, frames: usize) {
        if size.to_bits() == self.size.to_bits() {
            self.queued_size = None;
        } else if self.resize.is_some() {
            // Finish the two-tap fade before starting another. Dropping either
            // tap mid-fade would step the output.
            self.queued_size = Some((size, frames));
        } else {
            let mut blend = Ramp::new([0.0]);
            blend.set([1.0], frames);
            let delays =
                Self::TIMES.map(|channel| channel.map(|time| Self::delay(time, size, self.rate)));
            self.resize = Some(Resize { delays, blend });
            self.size = size;
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "tap blend is applied to f32 samples"
    )]
    fn step_resize(&mut self) -> Option<([[f64; 4]; 2], f32)> {
        let resize = self.resize.as_mut()?;
        let [blend] = resize.blend.step()?;
        if blend < 1.0 {
            return Some((resize.delays, blend as f32));
        }
        for (channel, delays) in self.lines.iter_mut().zip(resize.delays) {
            for (line, delay) in channel.iter_mut().zip(delays) {
                line.delay = delay;
            }
        }
        self.resize = None;
        if let Some((size, frames)) = self.queued_size.take() {
            self.resize(size, frames);
        }
        None
    }

    fn process(&mut self, input: Stereo) -> Stereo {
        let resize = self.step_resize();
        std::array::from_fn(|ch| {
            // Parallel combs with different lengths on each side. Low-pass the
            // feedback to absorb highs on each reflection, as room surfaces do.
            let input = input[ch].clamp(-1.0, 1.0) * (1.0 - self.feedback);
            let wet: f32 = self.lines[ch]
                .iter_mut()
                .zip(&mut self.filtered[ch])
                .enumerate()
                .map(|(i, (line, low))| {
                    let [mut echo] = line.read(line.delay);
                    if let Some((delays, blend)) = &resize {
                        let [target] = line.read(delays[ch][i]);
                        echo += (target - echo) * blend;
                    }
                    *low = echo * (1.0 - self.damp) + *low * self.damp;
                    line.write([input + self.feedback * *low]);
                    echo
                })
                .sum();
            wet * 0.25
        })
    }
}
