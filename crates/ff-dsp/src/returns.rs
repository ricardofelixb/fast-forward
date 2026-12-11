use std::mem;

use ff_clap::BlockTime;
use ff_core::{Block, CommandError, Return, ReturnEffect};

use crate::{
    clap_effect::{ClapSlot, PrepareEffect},
    effects::{Effect, Stereo},
    master::volume_gain,
    meter::Peak,
    ramp::Ramp,
    strip::pan_gains,
};

#[derive(Debug)]
pub(crate) struct ReturnMixer {
    input: Stereo,
    effects: Vec<Stage>,
    gain: Ramp<2>,
    pub(crate) peak: Peak,
}

#[derive(Debug)]
enum Stage {
    Native(Effect),
    Clap {
        slot: ClapSlot,
        bypassed: bool,
        previous: Option<usize>,
    },
}

pub(crate) fn return_gains(ret: &Return) -> Stereo {
    if ret.muted() {
        [0.0; 2]
    } else {
        let gain = volume_gain(ret.volume_db());
        pan_gains(ret.pan()).map(|pan| pan * gain)
    }
}

pub(crate) fn active_blocks(ret: &Return) -> impl Iterator<Item = &Block> {
    ret.effects()
        .iter()
        .filter(|effect| !effect.bypassed())
        .filter_map(ReturnEffect::block)
}

// Bypassed native blocks have no stage; bypassed CLAP effects keep running.
fn compiled_effects(ret: &Return) -> impl Iterator<Item = &ReturnEffect> {
    ret.effects()
        .iter()
        .filter(|effect| !effect.bypassed() || effect.clap().is_some())
}

impl ReturnMixer {
    pub(crate) fn new(ret: &Return, rate: u32) -> Self {
        Self::for_layout(ret, None, rate)
    }

    pub(crate) fn for_layout(ret: &Return, old: Option<&Return>, rate: u32) -> Self {
        Self {
            input: [0.0; 2],
            effects: compiled_effects(ret)
                .map(|effect| match effect {
                    ReturnEffect::Native { block, .. } => Stage::Native(Effect::new(block, rate)),
                    ReturnEffect::Clap {
                        id,
                        sound,
                        bypassed,
                    } => Stage::Clap {
                        slot: ClapSlot::new(format!("{} effect {id}", ret.id()), sound),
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

    pub(crate) fn configure(&mut self, block: usize, settings: [f64; 4], frames: usize) {
        let mut native = self.effects.iter_mut().filter_map(|stage| match stage {
            Stage::Native(effect) => Some(effect),
            Stage::Clap { .. } => None,
        });
        if let Some(effect) = native.nth(block) {
            effect.configure(settings, frames);
        }
    }

    pub(crate) fn prepare_live(
        &mut self,
        ret: &Return,
        rate: u32,
        prepare: &mut PrepareEffect<'_>,
    ) {
        for (stage, effect) in self.effects.iter_mut().zip(compiled_effects(ret)) {
            if let (Stage::Clap { slot, .. }, ReturnEffect::Clap { id, sound, .. }) =
                (stage, effect)
            {
                prepare(id, sound, &mut || slot.prepare_live(rate));
            }
        }
    }

    pub(crate) fn carry_clap(&mut self, old: &mut Self) {
        for stage in &mut self.effects {
            if let Stage::Clap {
                slot,
                previous: Some(index),
                ..
            } = stage
                && let Stage::Clap { slot: previous, .. } = &mut old.effects[*index]
            {
                slot.carry_state(previous);
            }
        }
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        for stage in &mut self.effects {
            if let Stage::Clap { slot, .. } = stage {
                slot.prepare_offline(rate)?;
            }
        }
        Ok(())
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "return gain is applied to f32 samples"
    )]
    pub(crate) fn process(&mut self, time: BlockTime) -> Result<Stereo, CommandError> {
        let mut frame = mem::take(&mut self.input);
        for stage in &mut self.effects {
            frame = match stage {
                Stage::Native(effect) => effect.process(frame),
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
        self.gain.step();
        let [left, right] = self.gain.value.map(|gain| gain as f32);
        Ok([frame[0] * left, frame[1] * right])
    }

    pub(crate) fn pending(&self) -> bool {
        self.gain.value.iter().any(|&gain| gain != 0.0)
            && self.effects.iter().any(|stage| match stage {
                Stage::Native(effect) => effect.pending(),
                Stage::Clap { slot, bypassed, .. } => !bypassed && slot.pending(),
            })
    }
}
