use std::{mem, sync::Arc};

use ff_clap::BlockTime;
use ff_core::{Block, BlockKind, CommandError, ControlOwner, Return, ReturnEffect};

use crate::{
    Compressor, CompressorSettings,
    automation::{AutomationFrame, BlockLanes, ParamLane, block_update_due, prepare_owner_params},
    clap_effect::{ClapSlot, PrepareEffect},
    effects::{Effect, Stereo},
    eq::{EqSettings, Equalizer, FLAT_BANDS, frequency_ceiling},
    master::volume_gain,
    meter::{Peak, StageId},
    ramp::Ramp,
    strip::{MixerLanes, linear_value, mixer_lanes, pan_gains},
};

#[derive(Debug)]
pub(crate) struct ReturnMixer {
    input: Stereo,
    pub(crate) chain_input: Peak,
    pub(crate) effects: EffectChain,
    gain: Ramp<2>,
    pub(crate) fader: ReturnFader,
    pub(crate) peak: Peak,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ReturnFader {
    volume: f64,
    pan: f64,
    mute: bool,
    lanes: MixerLanes,
}

impl ReturnFader {
    pub(crate) fn new(ret: &Return) -> Self {
        Self {
            volume: ret.volume_db(),
            pan: ret.pan(),
            mute: ret.muted(),
            lanes: mixer_lanes(ControlOwner::Return(ret), "pan"),
        }
    }

    fn gains(&self, time: Option<AutomationFrame>) -> Stereo {
        if self.mute {
            return [0.0; 2];
        }
        let [volume, pan] = [self.volume, self.pan];
        let [volume, pan] = match time {
            Some(time) => std::array::from_fn(|i| {
                self.lanes[i]
                    .as_deref()
                    .map_or([volume, pan][i], |lane| linear_value(lane, time))
            }),
            None => [volume, pan],
        };
        pan_gains(pan).map(|pan| pan * volume_gain(volume))
    }
}

impl ReturnMixer {
    pub(crate) fn new(ret: &Return, rate: u32) -> Self {
        Self::for_layout(ret, None, rate)
    }

    pub(crate) fn for_layout(ret: &Return, old: Option<&Return>, rate: u32) -> Self {
        let fader = ReturnFader::new(ret);
        Self {
            input: [0.0; 2],
            chain_input: Peak::default(),
            effects: EffectChain::compile(
                ControlOwner::Return(ret),
                old.map(Return::effects),
                rate,
            ),
            gain: Ramp::new(fader.gains(None).map(f64::from)),
            fader,
            peak: Peak::new(ret.id(), 'r'),
        }
    }

    pub(crate) fn add_input(&mut self, [left, right]: Stereo, gain: f32) {
        self.input[0] += left * gain;
        self.input[1] += right * gain;
    }

    pub(crate) fn swap_fader(&mut self, fader: &mut ReturnFader, frames: usize) {
        self.gain.set(fader.gains(None).map(f64::from), frames);
        mem::swap(&mut self.fader, fader);
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "return gain is applied to f32 samples"
    )]
    pub(crate) fn process(
        &mut self,
        time: BlockTime,
        automation: AutomationFrame,
        metered: bool,
    ) -> Result<Stereo, CommandError> {
        let input = mem::take(&mut self.input);
        if metered {
            self.chain_input.add(input);
        }
        let frame = self.effects.process(input, time, automation, metered)?;
        self.gain.step();
        let [left, right] = if self.fader.lanes.iter().any(Option::is_some) {
            self.fader.gains(Some(automation))
        } else {
            self.gain.value.map(|gain| gain as f32)
        };
        Ok([frame[0] * left, frame[1] * right])
    }

    pub(crate) fn pending(&self) -> bool {
        self.gain.value.iter().any(|&gain| gain != 0.0) && self.effects.pending()
    }
}

#[derive(Debug, Default)]
pub(crate) struct EffectChain(Vec<EffectStage>);

#[derive(Debug)]
struct EffectStage {
    id: StageId,
    peak: Peak,
    is_compressor: bool,
    previous: Option<usize>,
    kind: Stage,
    lanes: BlockLanes,
}

#[derive(Debug)]
enum Stage {
    Bypassed,
    Native(Effect),
    Eq {
        dsp: Box<Equalizer>,
        // Moving lanes update coefficients once per song block, like track EQs.
        last_update: Option<AutomationFrame>,
    },
    Compressor {
        dsp: Compressor,
        base: CompressorSettings,
    },
    Clap {
        slot: ClapSlot,
        bypassed: bool,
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

impl EffectChain {
    /// Compiles the master chain only for a render that reaches the full mix.
    pub(crate) fn master(project: &ff_core::Project, mix: bool, rate: u32) -> Self {
        if mix {
            Self::compile(ControlOwner::Master(project.master()), None, rate)
        } else {
            Self::default()
        }
    }

    pub(crate) fn compile(
        owner: ControlOwner<'_>,
        old: Option<&[ReturnEffect]>,
        rate: u32,
    ) -> Self {
        let effects = match owner {
            ControlOwner::Return(ret) => ret.effects(),
            ControlOwner::Master(master) => master.effects(),
            ControlOwner::Track(_) => unreachable!("tracks use InsertChain"),
        };
        Self(
            effects
                .iter()
                .map(|effect| {
                    let previous = old.and_then(|old| {
                        old.iter().position(|candidate| {
                            candidate.id() == effect.id()
                                && match (effect.clap(), candidate.clap()) {
                                    (Some(a), Some(b)) => a.same_assignment(b),
                                    (None, None) => {
                                        effect.block().map(Block::kind)
                                            == candidate.block().map(Block::kind)
                                    }
                                    _ => false,
                                }
                        })
                    });
                    let (is_compressor, kind) = match effect {
                        ReturnEffect::Native { block, bypassed } => {
                            let is_compressor = block.kind() == BlockKind::Compressor;
                            let kind = if *bypassed {
                                Stage::Bypassed
                            } else {
                                match BusSettings::new(block, rate) {
                                    BusSettings::Eq(gains) => Stage::Eq {
                                        dsp: Box::new(Equalizer::new(&eq_settings(gains, rate))),
                                        last_update: None,
                                    },
                                    BusSettings::Compressor(settings) => Stage::Compressor {
                                        dsp: Compressor::new(settings, rate),
                                        base: settings,
                                    },
                                    BusSettings::Native(_) => {
                                        Stage::Native(Effect::new(block, rate))
                                    }
                                }
                            };
                            (is_compressor, kind)
                        }
                        ReturnEffect::Clap {
                            id,
                            sound,
                            bypassed,
                        } => (
                            false,
                            Stage::Clap {
                                slot: ClapSlot::new(format!("{} effect {id}", owner.id()), sound)
                                    .with_params(prepare_owner_params(owner, Some(id))),
                                bypassed: *bypassed,
                            },
                        ),
                    };
                    EffectStage {
                        id: StageId::from_id(effect.id()),
                        peak: Peak::default(),
                        is_compressor,
                        previous,
                        kind,
                        lanes: effect.block().map_or_else(BlockLanes::default, |block| {
                            BlockLanes::new(owner, block)
                        }),
                    }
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
        let stage = self.0.get_mut(block);
        match (stage.map(|stage| &mut stage.kind), settings) {
            (Some(Stage::Native(effect)), BusSettings::Native(settings)) => {
                effect.configure(settings, frames);
            }
            (Some(Stage::Eq { dsp, .. }), BusSettings::Eq(gains)) => {
                dsp.set_settings(&eq_settings(gains, rate));
            }
            (Some(Stage::Compressor { dsp, base }), BusSettings::Compressor(settings)) => {
                *base = settings;
                dsp.set_settings(settings);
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
        for (stage, effect) in self.0.iter_mut().zip(effects) {
            if let (Stage::Clap { slot, .. }, ReturnEffect::Clap { id, sound, .. }) =
                (&mut stage.kind, effect)
            {
                prepare(id, sound, &mut || slot.prepare_live(rate));
            }
        }
    }

    pub(crate) fn carry_state(&mut self, old: &mut Self) {
        for stage in &mut self.0 {
            let Some(previous) = stage.previous.and_then(|index| old.0.get_mut(index)) else {
                continue;
            };
            mem::swap(&mut stage.peak, &mut previous.peak);
            match (&mut stage.kind, &mut previous.kind) {
                (Stage::Clap { slot, .. }, Stage::Clap { slot: prev, .. }) => {
                    slot.carry_processor(prev);
                }
                (Stage::Compressor { dsp, .. }, Stage::Compressor { dsp: prev, .. }) => {
                    dsp.carry_reduction(prev);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        for stage in &mut self.0 {
            if let Stage::Clap { slot, .. } = &mut stage.kind {
                slot.prepare_offline(rate)?;
            }
        }
        Ok(())
    }

    pub(crate) fn replace_params(&mut self, stage: usize, lanes: &mut Option<Arc<[ParamLane]>>) {
        if let Some(EffectStage {
            kind: Stage::Clap { slot, .. },
            ..
        }) = self.0.get_mut(stage)
        {
            slot.replace_params(lanes);
        }
    }

    pub(crate) fn replace_native_lanes(&mut self, stage: usize, lanes: &mut BlockLanes) {
        if let Some(stage) = self.0.get_mut(stage) {
            mem::swap(&mut stage.lanes, lanes);
            if let Stage::Eq { last_update, .. } = &mut stage.kind {
                *last_update = None;
            }
        }
    }

    pub(crate) fn reset_automation(&mut self) {
        for stage in &mut self.0 {
            match &mut stage.kind {
                Stage::Clap { slot, .. } => slot.reset_params(),
                Stage::Eq { last_update, .. } => *last_update = None,
                _ => {}
            }
        }
    }

    pub(crate) fn process(
        &mut self,
        mut frame: Stereo,
        time: BlockTime,
        automation: AutomationFrame,
        metered: bool,
    ) -> Result<Stereo, CommandError> {
        for stage in &mut self.0 {
            frame = match &mut stage.kind {
                Stage::Bypassed => frame,
                Stage::Native(effect) => effect.process(frame, &stage.lanes, Some(automation)),
                Stage::Eq { dsp, last_update } => {
                    if last_update.is_none()
                        || (!stage.lanes.is_empty() && block_update_due(*last_update, automation))
                    {
                        let mut values = crate::eq::EqValues::default();
                        for (band, name) in [(0, "low_gain"), (3, "mid_gain"), (7, "high_gain")] {
                            values[band].gain_db = stage.lanes.value(name, automation);
                        }
                        dsp.automate(&values);
                        *last_update = Some(automation);
                    }
                    dsp.process(frame)
                }
                Stage::Compressor { dsp, base } => {
                    let settings =
                        crate::compressor::automated_settings(*base, &stage.lanes, automation);
                    if settings != dsp.settings() {
                        dsp.set_settings(settings);
                    }
                    dsp.process(frame, None)
                }
                Stage::Clap {
                    slot,
                    bypassed: false,
                } => slot.process(frame, time, Some(automation))?,
                Stage::Clap { slot, .. } => {
                    slot.advance_bypassed(time);
                    frame
                }
            };
            if metered {
                stage.peak.add(frame);
            }
        }
        Ok(frame)
    }

    pub(crate) fn stage_meters(
        &mut self,
    ) -> impl Iterator<Item = (StageId, &mut Peak, Option<f32>)> {
        self.0.iter_mut().map(|stage| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "compressor meter reduction uses f32"
            )]
            let reduction = match &stage.kind {
                Stage::Compressor { dsp, .. } => Some(dsp.reduction_db() as f32),
                Stage::Bypassed if stage.is_compressor => Some(0.0),
                _ => None,
            };
            (stage.id, &mut stage.peak, reduction)
        })
    }

    pub(crate) fn pending(&self) -> bool {
        self.0.iter().any(|stage| match &stage.kind {
            Stage::Native(effect) => effect.pending(),
            Stage::Clap { slot, bypassed } => !bypassed && slot.pending(),
            Stage::Bypassed | Stage::Eq { .. } | Stage::Compressor { .. } => false,
        })
    }
}
