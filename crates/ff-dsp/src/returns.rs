use std::mem;

use ff_clap::BlockTime;
use ff_core::{Block, BlockKind, CommandError, Return, ReturnEffect};

use crate::{
    Compressor, CompressorSettings,
    clap_effect::{ClapSlot, PrepareEffect},
    effects::{Effect, Stereo},
    eq::{EqSettings, Equalizer, FLAT_BANDS, frequency_ceiling},
    master::volume_gain,
    meter::Peak,
    ramp::Ramp,
    strip::pan_gains,
};

#[derive(Debug)]
pub(crate) struct ReturnMixer {
    input: Stereo,
    pub(crate) effects: EffectChain,
    gain: Ramp<2>,
    pub(crate) peak: Peak,
}

pub(crate) fn return_gains(ret: &Return) -> Stereo {
    if ret.muted() {
        [0.0; 2]
    } else {
        let gain = volume_gain(ret.volume_db());
        pan_gains(ret.pan()).map(|pan| pan * gain)
    }
}

impl ReturnMixer {
    pub(crate) fn new(ret: &Return, rate: u32) -> Self {
        Self::for_layout(ret, None, rate)
    }

    pub(crate) fn for_layout(ret: &Return, old: Option<&Return>, rate: u32) -> Self {
        Self {
            input: [0.0; 2],
            effects: EffectChain::compile(ret.id(), ret.effects(), old.map(Return::effects), rate),
            gain: Ramp::new(return_gains(ret).map(f64::from)),
            peak: Peak::new(ret.id(), 'r'),
        }
    }

    pub(crate) fn add_input(&mut self, [left, right]: Stereo, gain: f32) {
        self.input[0] += left * gain;
        self.input[1] += right * gain;
    }

    pub(crate) fn set_gain(&mut self, gain: Stereo, frames: usize) {
        self.gain.set(gain.map(f64::from), frames);
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "return gain is applied to f32 samples"
    )]
    pub(crate) fn process(&mut self, time: BlockTime) -> Result<Stereo, CommandError> {
        let frame = self.effects.process(mem::take(&mut self.input), time)?;
        self.gain.step();
        let [left, right] = self.gain.value.map(|gain| gain as f32);
        Ok([frame[0] * left, frame[1] * right])
    }

    pub(crate) fn pending(&self) -> bool {
        self.gain.value.iter().any(|&gain| gain != 0.0) && self.effects.pending()
    }
}

#[derive(Debug, Default)]
pub(crate) struct EffectChain(Vec<Stage>);

#[derive(Debug)]
enum Stage {
    Native(Effect),
    Eq(Box<Equalizer>),
    Compressor(Compressor),
    Clap {
        slot: ClapSlot,
        bypassed: bool,
        previous: Option<usize>,
    },
}

#[derive(Debug)]
pub(crate) enum BusSettings {
    Native([f64; 4]),
    Eq([f64; 3]),
    Compressor(CompressorSettings),
}

impl BusSettings {
    pub(crate) fn new(block: &Block, rate: u32) -> Self {
        let number = |name| {
            block
                .value(name)
                .and_then(|value| value.as_f64())
                .expect("every bus control has a numeric default")
        };
        match block.kind() {
            BlockKind::Eq => Self::Eq(["low_gain", "mid_gain", "high_gain"].map(number)),
            BlockKind::Compressor => Self::Compressor(CompressorSettings {
                threshold_db: number("threshold"),
                ratio: number("ratio"),
                attack_ms: number("attack"),
                release_ms: number("release"),
                makeup_db: number("makeup"),
            }),
            _ => Self::Native(Effect::settings(block, rate)),
        }
    }
}

fn eq_settings(gains: [f64; 3], rate: u32) -> EqSettings {
    let rate = rate.clamp(8_000, 384_000);
    let mut bands = FLAT_BANDS;
    for (index, gain) in [(0, gains[0]), (3, gains[1]), (7, gains[2])] {
        bands[index].gain_db = gain;
    }
    let ceiling = frequency_ceiling(f64::from(rate));
    EqSettings::new(
        rate,
        bands.map(|mut band| {
            band.frequency_hz = band.frequency_hz.min(ceiling);
            band
        }),
    )
    .expect("bus EQ gains and frequencies are bounded")
}

pub(crate) fn active_blocks(effects: &[ReturnEffect]) -> impl Iterator<Item = &Block> {
    effects
        .iter()
        .filter(|effect| !effect.bypassed())
        .filter_map(ReturnEffect::block)
}

// Bypassed native blocks have no stage; bypassed CLAP effects keep running.
fn compiled_effects(effects: &[ReturnEffect]) -> impl Iterator<Item = &ReturnEffect> {
    effects
        .iter()
        .filter(|effect| !effect.bypassed() || effect.clap().is_some())
}

impl EffectChain {
    pub(crate) fn compile(
        owner: &str,
        effects: &[ReturnEffect],
        old: Option<&[ReturnEffect]>,
        rate: u32,
    ) -> Self {
        Self(
            compiled_effects(effects)
                .map(|effect| match effect {
                    ReturnEffect::Native { block, .. } => match BusSettings::new(block, rate) {
                        BusSettings::Eq(gains) => {
                            Stage::Eq(Box::new(Equalizer::new(&eq_settings(gains, rate))))
                        }
                        BusSettings::Compressor(settings) => {
                            Stage::Compressor(Compressor::new(settings, rate))
                        }
                        BusSettings::Native(_) => Stage::Native(Effect::new(block, rate)),
                    },
                    ReturnEffect::Clap {
                        id,
                        sound,
                        bypassed,
                    } => Stage::Clap {
                        slot: ClapSlot::new(format!("{owner} effect {id}"), sound),
                        bypassed: *bypassed,
                        previous: old.and_then(|old| {
                            compiled_effects(old).position(|effect| {
                                effect.id() == id
                                    && effect.clap().is_some_and(|old| sound.same_assignment(old))
                            })
                        }),
                    },
                })
                .collect(),
        )
    }

    pub(crate) fn configure(
        &mut self,
        block: usize,
        settings: BusSettings,
        rate: u32,
        frames: usize,
    ) {
        let stage = self
            .0
            .iter_mut()
            .filter(|stage| !matches!(stage, Stage::Clap { .. }))
            .nth(block);
        match (stage, settings) {
            (Some(Stage::Native(effect)), BusSettings::Native(settings)) => {
                effect.configure(settings, frames);
            }
            (Some(Stage::Eq(eq)), BusSettings::Eq(gains)) => {
                eq.set_settings(&eq_settings(gains, rate));
            }
            (Some(Stage::Compressor(comp)), BusSettings::Compressor(settings)) => {
                comp.set_settings(settings);
            }
            _ => {}
        }
    }

    pub(crate) fn prepare_live(
        &mut self,
        effects: &[ReturnEffect],
        rate: u32,
        prepare: &mut PrepareEffect<'_>,
    ) {
        for (stage, effect) in self.0.iter_mut().zip(compiled_effects(effects)) {
            if let (Stage::Clap { slot, .. }, ReturnEffect::Clap { id, sound, .. }) =
                (stage, effect)
            {
                prepare(id, sound, &mut || slot.prepare_live(rate));
            }
        }
    }

    pub(crate) fn carry_clap(&mut self, old: &mut Self) {
        for stage in &mut self.0 {
            if let Stage::Clap {
                slot,
                previous: Some(index),
                ..
            } = stage
                && let Stage::Clap { slot: previous, .. } = &mut old.0[*index]
            {
                slot.carry_state(previous);
            }
        }
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        for stage in &mut self.0 {
            if let Stage::Clap { slot, .. } = stage {
                slot.prepare_offline(rate)?;
            }
        }
        Ok(())
    }

    pub(crate) fn process(
        &mut self,
        mut frame: Stereo,
        time: BlockTime,
    ) -> Result<Stereo, CommandError> {
        for stage in &mut self.0 {
            frame = match stage {
                Stage::Native(effect) => effect.process(frame),
                Stage::Eq(eq) => eq.process(frame),
                Stage::Compressor(comp) => comp.process(frame, None),
                Stage::Clap {
                    slot,
                    bypassed: false,
                    ..
                } => slot.process(frame, time, None)?,
                Stage::Clap { slot, .. } => {
                    slot.advance_bypassed(time);
                    frame
                }
            };
        }
        Ok(frame)
    }

    pub(crate) fn pending(&self) -> bool {
        self.0.iter().any(|stage| match stage {
            Stage::Native(effect) => effect.pending(),
            Stage::Clap { slot, bypassed, .. } => !bypassed && slot.pending(),
            Stage::Eq(_) | Stage::Compressor(_) => false,
        })
    }
}
