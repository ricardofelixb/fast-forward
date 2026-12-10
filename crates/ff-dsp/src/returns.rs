use std::mem;

use ff_core::{Block, Return};

use crate::{
    effects::{Effect, Stereo},
    master::volume_gain,
    meter::Peak,
    ramp::Ramp,
    strip::pan_gains,
};

#[derive(Debug)]
pub(crate) struct ReturnMixer {
    input: Stereo,
    effects: Vec<Effect>,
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

pub(crate) fn active_blocks(ret: &Return) -> impl Iterator<Item = &Block> {
    ret.effects()
        .iter()
        .filter(|effect| !effect.bypassed())
        .filter_map(ff_core::ReturnEffect::block)
}

impl ReturnMixer {
    pub(crate) fn new(ret: &Return, rate: u32) -> Self {
        Self {
            input: [0.0; 2],
            effects: active_blocks(ret)
                .map(|block| Effect::new(block, rate))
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
        if let Some(effect) = self.effects.get_mut(block) {
            effect.configure(settings, frames);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "return gain is applied to f32 samples"
    )]
    pub(crate) fn process(&mut self) -> Stereo {
        let mut frame = mem::take(&mut self.input);
        for effect in &mut self.effects {
            frame = effect.process(frame);
        }
        self.gain.step();
        let [left, right] = self.gain.value.map(|gain| gain as f32);
        [frame[0] * left, frame[1] * right]
    }

    pub(crate) fn pending(&self) -> bool {
        self.gain.value.iter().any(|&gain| gain != 0.0) && self.effects.iter().any(Effect::pending)
    }
}
