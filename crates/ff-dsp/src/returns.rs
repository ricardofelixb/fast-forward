use std::mem;

use ff_core::Return;

use crate::{
    effects::{Effect, Stereo},
    master::volume_gain,
    strip::pan_gains,
};

#[derive(Debug)]
pub(crate) struct ReturnMixer {
    input: Stereo,
    effects: Vec<Effect>,
    gain: Stereo,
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
        Self {
            input: [0.0; 2],
            effects: ret
                .effects()
                .iter()
                .map(|block| Effect::new(block, rate))
                .collect(),
            gain: return_gains(ret),
        }
    }

    pub(crate) fn add_input(&mut self, [left, right]: Stereo, gain: f32) {
        self.input[0] += left * gain;
        self.input[1] += right * gain;
    }

    pub(crate) fn process(&mut self) -> Stereo {
        let input = mem::take(&mut self.input);
        let [left, right] = self
            .effects
            .iter_mut()
            .fold(input, |frame, effect| effect.process(frame));
        [left * self.gain[0], right * self.gain[1]]
    }

    pub(crate) fn pending(&self) -> bool {
        self.gain.iter().any(|&gain| gain != 0.0) && self.effects.iter().any(Effect::pending)
    }
}
