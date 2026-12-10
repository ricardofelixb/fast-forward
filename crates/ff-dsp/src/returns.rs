use std::mem;

use ff_clap::BlockTime;
use ff_core::{Block, CommandError, Return, ReturnEffect};

use crate::{
    clap_effect::ClapSlot,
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
    Clap { slot: ClapSlot, bypassed: bool },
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

impl ReturnMixer {
    pub(crate) fn new(ret: &Return, rate: u32) -> Self {
        Self {
            input: [0.0; 2],
            effects: ret
                .effects()
                .iter()
                .filter_map(|effect| match effect {
                    ReturnEffect::Native {
                        block,
                        bypassed: false,
                    } => Some(Stage::Native(Effect::new(block, rate))),
                    ReturnEffect::Native { .. } => None,
                    ReturnEffect::Clap {
                        id,
                        sound,
                        bypassed,
                    } => Some(Stage::Clap {
                        slot: ClapSlot::new(format!("{} effect {id}", ret.id()), sound),
                        bypassed: *bypassed,
                    }),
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
                } => slot.process(frame, time)?,
                Stage::Clap { .. } => frame,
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
                Stage::Clap { slot, bypassed } => !bypassed && slot.pending(),
            })
    }
}
