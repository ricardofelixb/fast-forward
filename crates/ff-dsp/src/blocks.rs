//! Voice processors used by the patch compiler.

mod amp;
mod env;
mod filter;
mod lfo;
mod noise;
mod osc;
mod sampler;

use std::sync::Arc;

use ff_core::{Block, BlockKind, BlockParamType};

use self::{
    amp::Amp, env::Env, filter::Filter, lfo::Lfo, noise::Noise, osc::Osc, sampler::Sampler,
};
use crate::Pcm;

/// Note context shared by all blocks in a voice.
#[derive(Clone, Copy, Debug)]
pub struct NoteFrame {
    /// MIDI note number.
    pub midi: u8,
    /// MIDI velocity normalized to 0–1.
    pub velocity: f32,
    /// Samples since note on.
    pub age: usize,
    /// Length of the held portion in samples.
    pub held: usize,
}

/// One initialized block with its own mutable sample state.
#[derive(Clone, Copy, Debug)]
pub struct BlockDsp(Processor);

#[derive(Clone, Copy, Debug)]
enum Processor {
    Osc(Osc),
    Noise(Noise),
    Filter(Filter),
    Env(Env),
    Lfo(Lfo),
    Amp(Amp),
    Sampler(Sampler),
}

impl BlockDsp {
    /// Binds validated settings once, before processing samples.
    ///
    /// # Panics
    /// Panics if the block has invalid settings or the catalog and DSP disagree.
    pub fn new(block: &Block) -> Self {
        Self::at_rate(block, crate::SAMPLE_RATE, None)
    }

    pub(crate) fn at_rate(block: &Block, rate: u32, sample: Option<(usize, u32)>) -> Self {
        let specs = block.kind().spec().params;
        let used = std::cell::Cell::new(0_u64);
        let settings = |name: &str| {
            if cfg!(debug_assertions) {
                let index = specs
                    .iter()
                    .position(|param| param.name == name)
                    .expect("every DSP setting has catalog metadata");
                used.set(used.get() | (1 << index));
            }
            block
                .value(name)
                .expect("every DSP setting has an editable default")
        };
        let number = |name: &str| {
            settings(name)
                .as_f64()
                .expect("this catalog setting is numeric")
        };
        let wave = |name| {
            Wave::from_name(
                settings(name)
                    .as_str()
                    .expect("this catalog setting is a choice"),
            )
        };
        let processor = match block.kind() {
            BlockKind::Osc => Processor::Osc(Osc::new(
                wave("wave"),
                number("octave") * 12.0 + number("semi") + number("detune") / 100.0,
                number("level"),
                rate,
                osc_unison(number),
            )),
            BlockKind::Noise => Processor::Noise(Noise::new(number("level"))),
            BlockKind::Filter => Processor::Filter(Filter::new(
                settings("mode").as_str().expect("mode is a choice"),
                number("cutoff"),
                number("resonance"),
                number("keytrack"),
                rate,
            )),
            BlockKind::Env => Processor::Env(Env::new(
                number("attack"),
                number("decay"),
                number("sustain"),
                number("release"),
                number("velocity"),
                rate,
            )),
            BlockKind::Lfo => Processor::Lfo(Lfo::new(wave("shape"), number("rate"), rate)),
            BlockKind::Amp => Processor::Amp(Amp(number("gain"))),
            BlockKind::Sampler => {
                // The graph resolves the reference; drum playback is a separate mode.
                drop(settings("sample"));
                Processor::Sampler(Sampler::new(
                    number("key"),
                    settings("mode").as_str() == Some("drum"),
                    rate,
                    sample,
                ))
            }
            BlockKind::Drive
            | BlockKind::Delay
            | BlockKind::Reverb
            | BlockKind::Chorus
            | BlockKind::Eq
            | BlockKind::Compressor => {
                unreachable!("track and bus blocks do not run in a voice")
            }
        };
        debug_assert!(
            specs
                .iter()
                .enumerate()
                .all(|(i, param)| matches!(param.ty, BlockParamType::Modulation)
                    || (used.get() & (1 << i)) != 0),
            "unbound parameter on {:?}",
            block.kind()
        );
        Self(processor)
    }

    pub(crate) fn automate(
        self,
        settings: &mut [f64; 6],
        pitch: [f64; 3],
        rate: u32,
        value: impl Fn(&str) -> Option<f64>,
    ) {
        let get = |name, base| value(name).unwrap_or(base);
        let stepped = |name, base| value(name).map_or(base, f64::round);
        match self.0 {
            Processor::Osc(_) => {
                let [octave, semi, detune] = pitch;
                settings[0] += (stepped("octave", octave) - octave) * 12.0
                    + (stepped("semi", semi) - semi)
                    + (get("detune", detune) - detune) / 100.0;
                settings[1] = get("level", settings[1]);
            }
            Processor::Noise(_) => settings[0] = get("level", settings[0]),
            Processor::Filter(_) => {
                settings[1] = get("resonance", settings[1]);
                settings[2] = get("keytrack", settings[2]);
            }
            Processor::Env(_) => {
                let rate = f64::from(rate);
                for (i, key) in [(0, "attack"), (1, "decay"), (3, "release")] {
                    if let Some(seconds) = value(key) {
                        settings[i] = (seconds * rate).round().max(1.0);
                    }
                }
                settings[2] = get("sustain", settings[2]);
                settings[4] = get("velocity", settings[4]);
            }
            Processor::Lfo(_) => settings[0] = get("rate", settings[0]),
            Processor::Amp(_) => settings[0] = get("gain", settings[0]),
            Processor::Sampler(_) => settings[0] = stepped("key", settings[0]),
        }
    }

    pub(crate) fn settings(self) -> [f64; 6] {
        match self.0 {
            Processor::Osc(o) => [
                o.offset, o.level, o.wave[0], o.wave[1], o.wave[2], o.wave[3],
            ],
            Processor::Noise(n) => [n.level, 0.0, 0.0, 0.0, 0.0, 0.0],
            Processor::Filter(f) => [
                f.cutoff,
                f.resonance,
                f.keytrack,
                f.mode[0],
                f.mode[1],
                f.mode[2],
            ],
            Processor::Env(e) => [
                e.attack as f64,
                e.decay as f64,
                e.sustain,
                e.release as f64,
                e.velocity,
                0.0,
            ],
            Processor::Lfo(l) => [l.rate, 0.0, l.wave[0], l.wave[1], l.wave[2], l.wave[3]],
            Processor::Amp(a) => [a.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Processor::Sampler(s) => [s.key, s.drum, 0.0, 0.0, 0.0, 0.0],
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "envelope times are validated positive sample counts"
    )]
    pub(crate) fn configure(&mut self, [a, b, c, d, e, f]: [f64; 6]) {
        match &mut self.0 {
            Processor::Osc(o) => (o.offset, o.level, o.wave) = (a, b, [c, d, e, f]),
            Processor::Noise(n) => n.level = a,
            Processor::Filter(filter) => {
                (
                    filter.cutoff,
                    filter.resonance,
                    filter.keytrack,
                    filter.mode,
                ) = (a, b, c, [d, e, f]);
            }
            Processor::Env(env) => {
                (
                    env.attack,
                    env.decay,
                    env.sustain,
                    env.release,
                    env.velocity,
                ) = (
                    a.round() as usize,
                    b.round() as usize,
                    c,
                    d.round() as usize,
                    e,
                );
            }
            Processor::Lfo(l) => (l.rate, l.wave) = (a, [c, d, e, f]),
            Processor::Amp(amp) => amp.0 = a,
            Processor::Sampler(sampler) => (sampler.key, sampler.drum) = (a, b),
        }
    }

    /// Resolves an input or modulation port to its index in the sample input array.
    pub fn input(&self, port: &str) -> Option<usize> {
        let ports: &[&str] = match self.0 {
            Processor::Osc(_) => &["pitch", "level"],
            Processor::Noise(_) => &["level"],
            Processor::Filter(_) => &["in", "cutoff", "resonance"],
            Processor::Env(_) | Processor::Sampler(_) => &[],
            Processor::Lfo(_) => &["rate"],
            Processor::Amp(_) => &["in", "cv", "gain"],
        };
        ports.iter().position(|&name| name == port)
    }

    /// Initializes deterministic noise state at note on.
    pub fn seed(&mut self, seed: u32) {
        if let Processor::Noise(noise) = &mut self.0 {
            noise.seed(seed);
        }
    }

    /// Returns this block's envelope release length, if it is an envelope.
    pub fn release(&self) -> Option<usize> {
        match self.0 {
            Processor::Env(env) => Some(env.release),
            Processor::Amp(_)
            | Processor::Filter(_)
            | Processor::Lfo(_)
            | Processor::Noise(_)
            | Processor::Osc(_)
            | Processor::Sampler(_) => None,
        }
    }

    /// Processes one sample without a sample pool. The caller supplies summed audio,
    /// CV and modulation inputs.
    pub fn sample(&mut self, inputs: [f64; 3], note: NoteFrame) -> f32 {
        self.sample_with(inputs, note, &[])
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "voice buffers store f32 audio"
    )]
    pub(crate) fn sample_with(
        &mut self,
        [a, b, c]: [f64; 3],
        note: NoteFrame,
        samples: &[Arc<Pcm>],
    ) -> f32 {
        let sample = match &mut self.0 {
            Processor::Osc(osc) => osc.sample(note.midi, a, b),
            Processor::Noise(noise) => noise.sample(a),
            Processor::Filter(filter) => filter.sample(note.midi, a, b, c),
            Processor::Env(env) => env.sample(note),
            Processor::Lfo(lfo) => lfo.sample(a),
            Processor::Amp(amp) => amp.sample(a, b, c),
            Processor::Sampler(sampler) => sampler.sample(note.midi, samples),
        };
        sample.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    }
}

pub(crate) fn osc_pitch(block: &Block) -> [f64; 3] {
    if block.kind() == BlockKind::Osc {
        ["octave", "semi", "detune"].map(|name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("oscillator pitch is numeric")
        })
    } else {
        [0.0; 3]
    }
}

/// Whether an edit can keep the osc's compiled phase bank and ratios.
pub(crate) fn same_osc_unison(a: &Block, b: &Block) -> bool {
    let read = |block: &Block| {
        osc_unison(|name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("unison settings are numeric")
        })
    };
    a.kind() != BlockKind::Osc || a == b || read(a) == read(b)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the catalog validates the unison count as an integer from 1 to 7"
)]
fn osc_unison(number: impl Fn(&str) -> f64) -> Option<(u8, f64)> {
    let count = number("unison") as u8;
    let spread = number("spread");
    (count > 1 && spread > 0.0).then_some((count, spread))
}

#[derive(Clone, Copy, Debug)]
enum Wave {
    Saw,
    Sine,
    Square,
    Triangle,
}

impl Wave {
    fn from_name(name: &str) -> Self {
        match name {
            "saw" => Self::Saw,
            "sine" => Self::Sine,
            "square" => Self::Square,
            "triangle" => Self::Triangle,
            _ => unreachable!("validated waveform {name}"),
        }
    }

    const ALL: [Self; 4] = [Self::Saw, Self::Sine, Self::Square, Self::Triangle];

    const fn weights(self) -> [f64; 4] {
        let mut weights = [0.0; 4];
        weights[self as usize] = 1.0;
        weights
    }

    fn mix(weights: [f64; 4], phase: f64, step: f64) -> f64 {
        Self::ALL
            .into_iter()
            .zip(weights)
            .filter(|&(_, weight)| weight > 0.0)
            .map(|(wave, weight)| weight * wave.sample(phase, step))
            .sum()
    }

    fn sample(self, phase: f64, step: f64) -> f64 {
        match self {
            Self::Saw => 2.0 * phase - 1.0 - blep(phase, step),
            Self::Sine => (std::f64::consts::TAU * phase).sin(),
            Self::Square => {
                (if phase < 0.5 { 1.0 } else { -1.0 }) + blep(phase, step)
                    - blep((phase + 0.5).fract(), step)
            }
            Self::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
        }
    }
}

// Polynomial correction around each discontinuity. Pass step zero for raw LFO shapes.
fn blep(phase: f64, step: f64) -> f64 {
    if phase < step {
        let x = phase / step;
        x + x - x * x - 1.0
    } else if phase > 1.0 - step {
        let x = (phase - 1.0) / step;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}
