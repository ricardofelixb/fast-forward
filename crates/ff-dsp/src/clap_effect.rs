use std::{mem, sync::Arc};

use ff_clap::{BLOCK_FRAMES, BlockTime, ClapError, OfflineEffect, StateHandle};
use ff_core::{ClapSound, CommandError};

use crate::{
    automation::{AutomationFrame, ParamLane, ParamSchedule},
    effects::{QUIET, Stereo},
};

/// Lets the host reuse an existing effect or register the result of activating it.
pub type PrepareEffect<'a> =
    dyn FnMut(&str, &ClapSound, &mut dyn FnMut() -> Result<StateHandle, CommandError>) + 'a;

/// Adapts the frame mixer to CLAP blocks without depending on its caller's chunk size.
#[derive(Debug)]
pub(crate) struct ClapSlot {
    location: String,
    sound: ClapSound,
    running: Option<Box<Running>>,
    params: Option<ParamSchedule>,
}

#[derive(Debug)]
struct Running {
    effect: OfflineEffect,
    live: bool,
    failed: bool,
    input: [Stereo; BLOCK_FRAMES],
    output: [Stereo; BLOCK_FRAMES],
    audible_end: usize,
    ringing: bool,
    offset: usize,
    block_time: Option<BlockTime>,
    block_automation: Option<AutomationFrame>,
    state_loads: u64,
}

impl ClapSlot {
    pub(crate) fn new(location: String, sound: &ClapSound) -> Self {
        Self {
            location,
            sound: sound.clone(),
            running: None,
            params: None,
        }
    }

    pub(crate) fn with_params(mut self, lanes: Option<Arc<[ParamLane]>>) -> Self {
        self.params = Some(ParamSchedule::new(lanes));
        self
    }

    pub(crate) fn replace_params(&mut self, lanes: &mut Option<Arc<[ParamLane]>>) {
        if let Some(params) = &mut self.params {
            mem::swap(&mut params.lanes, lanes);
            self.reset_params();
        }
    }

    pub(crate) fn reset_params(&mut self) {
        if let Some(params) = &mut self.params {
            params.reset();
        }
        // Do not send a value from a partial block that started before the jump.
        if let Some(running) = &mut self.running {
            running.block_automation = None;
        }
    }

    fn activate(&self, rate: u32, live: bool) -> Result<Box<Running>, CommandError> {
        let prepare = if live {
            ff_clap::prepare_live_effect
        } else {
            ff_clap::prepare_effect
        };
        let effect = prepare(self.sound.clap_id(), rate, self.sound.state().cloned())
            .map_err(|error| self.error(error))?;
        Ok(Box::new(Running {
            effect,
            live,
            failed: false,
            input: [[0.0; 2]; BLOCK_FRAMES],
            output: [[0.0; 2]; BLOCK_FRAMES],
            audible_end: 0,
            ringing: false,
            offset: 0,
            block_time: None,
            block_automation: None,
            state_loads: 0,
        }))
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        self.running = Some(self.activate(rate, false)?);
        Ok(())
    }

    pub(crate) fn prepare_live(&mut self, rate: u32) -> Result<StateHandle, CommandError> {
        let running = self.activate(rate, true)?;
        let handle = running.effect.state_handle();
        self.running = Some(running);
        Ok(handle)
    }

    pub(crate) fn carry_state(&mut self, old: &mut Self) {
        if self.running.is_none() && self.sound.same_assignment(&old.sound) {
            mem::swap(self, old);
        }
    }

    /// Keeps the active processor while installing the incoming chain's schedule.
    pub(crate) fn carry_processor(&mut self, old: &mut Self) {
        if self.running.is_none() && self.sound.same_assignment(&old.sound) {
            mem::swap(&mut self.running, &mut old.running);
            self.reset_params();
        }
    }

    pub(crate) fn unprepared(&self) -> Option<CommandError> {
        self.running
            .is_none()
            .then(|| self.error("offline effect was not prepared"))
    }

    pub(crate) fn process(
        &mut self,
        input: Stereo,
        time: BlockTime,
        automation: Option<AutomationFrame>,
    ) -> Result<Stereo, CommandError> {
        let Some(running) = &mut self.running else {
            return Ok(input);
        };
        let params = self.params.as_mut();
        if running.live {
            return Ok(running.process_live(input, time, automation, params));
        }
        running
            .process(input, time, automation, params)
            .map_err(|error| self.error(error))
    }

    pub(crate) fn advance_bypassed(&mut self, time: BlockTime) {
        if let Some(running) = &mut self.running
            && running.live
        {
            running.process_live([0.0; 2], time, None, None);
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.running.as_ref().is_some_and(|running| {
            // The plugin can stop ringing before the mixer has played its last block.
            running.ringing || running.offset < running.audible_end
        })
    }

    fn error(&self, detail: impl std::fmt::Display) -> CommandError {
        CommandError::new(
            "clap_unavailable",
            format!(
                "{}: CLAP effect {:?}: {detail}",
                self.location,
                self.sound.clap_id()
            ),
            "Check that a compatible stereo effect with this descriptor ID is installed.",
        )
    }
}

impl Running {
    fn process_live(
        &mut self,
        input: Stereo,
        time: BlockTime,
        automation: Option<AutomationFrame>,
        params: Option<&mut ParamSchedule>,
    ) -> Stereo {
        if !self.failed
            && let Ok(output) = self.process(input, time, automation, params)
        {
            return output;
        }
        // Keep ownership until retirement; do not format an error or dispose here.
        self.failed = true;
        input
    }

    fn process(
        &mut self,
        input: Stereo,
        time: BlockTime,
        automation: Option<AutomationFrame>,
        params: Option<&mut ParamSchedule>,
    ) -> Result<Stereo, ClapError> {
        if self.offset == 0 {
            self.block_time = Some(time);
            self.block_automation = automation;
        }
        let output = self.output[self.offset];
        self.input[self.offset] = input;
        self.offset += 1;
        if self.offset == BLOCK_FRAMES {
            let time = self
                .block_time
                .expect("the first input frame set block time");
            self.offset = 0;
            let edges = match (self.block_automation, params) {
                (Some(song), Some(params)) => {
                    let loads = self.effect.state_loads();
                    if loads != self.state_loads {
                        self.state_loads = loads;
                        params.reset();
                    }
                    params.at_block_start(song, time.frame)
                }
                _ => &[],
            };
            self.ringing = self.effect.process(&self.input, edges, time)?;
            self.output = std::array::from_fn(|offset| self.effect.sample(offset));
            self.audible_end = self
                .output
                .iter()
                .rposition(|frame| frame.iter().any(|sample| sample.abs() >= QUIET))
                .map_or(0, |last| last + 1);
        }
        Ok(output)
    }
}
