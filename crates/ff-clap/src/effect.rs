use std::{fmt, sync::Arc};

use clack_extensions::tail::TailLength;
use clack_host::{events::event_types::ParamValueEvent, prelude::*};
use rtrb::Consumer;

use crate::{
    BLOCK_FRAMES, BlockTime, ClapError, ParamEdge, StateHandle,
    offline::AudioProcessor,
    owner::{Ports, Role, prepare},
    params::{PARAM_QUEUE, ParamChange},
};

const AUTOMATION_EVENTS: usize = 128;
const QUIET: f32 = 0.000_031_622_777; // -90 dBFS

/// A stereo effect's audio handle and reusable buffers.
pub struct OfflineEffect {
    audio: AudioProcessor,
    params: Consumer<ParamChange>,
    ring: Ring,
    latency: u32,
    rate: u32,
}

impl fmt::Debug for OfflineEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OfflineEffect").finish_non_exhaustive()
    }
}

/// Activates and starts an effect in offline mode, optionally restoring saved state.
///
/// # Errors
/// Returns an error if the effect cannot be resolved, restored, or started offline.
pub fn prepare_effect(
    id: &str,
    rate: u32,
    state: Option<Arc<[u8]>>,
) -> Result<OfflineEffect, ClapError> {
    prepare_stereo(id, rate, state, true)
}

/// Activates a live effect without starting processing.
///
/// # Errors
/// Returns an error if the effect cannot be resolved, restored, or activated.
pub fn prepare_live_effect(
    id: &str,
    rate: u32,
    state: Option<Arc<[u8]>>,
) -> Result<OfflineEffect, ClapError> {
    prepare_stereo(id, rate, state, false)
}

fn prepare_stereo(
    id: &str,
    rate: u32,
    state: Option<Arc<[u8]>>,
    offline: bool,
) -> Result<OfflineEffect, ClapError> {
    let (audio, Ports::Effect(_, latency, params)) = prepare(
        Role::Effect,
        id,
        state,
        rate,
        offline,
        PARAM_QUEUE + AUTOMATION_EVENTS,
    )?
    else {
        unreachable!("the owner validated an effect")
    };
    Ok(OfflineEffect {
        audio,
        params,
        ring: Ring::default(),
        latency,
        rate,
    })
}

impl OfflineEffect {
    /// Processes stereo frames and returns whether the effect still rings after this block.
    /// Automation is time-ordered. Queued edits arrive first at offset zero.
    /// A live block during reactivation is silent and returns `false`.
    ///
    /// # Errors
    /// Returns an error for invalid frames, more than 128 automation events, or a plugin failure.
    pub fn process(
        &mut self,
        input: &[[f32; 2]],
        params: &[ParamEdge],
        time: BlockTime,
    ) -> Result<bool, ClapError> {
        let len = input.len();
        if !(1..=BLOCK_FRAMES).contains(&len) || params.len() > AUTOMATION_EVENTS {
            return Err(ClapError::RenderSettings);
        }
        if params.windows(2).any(|pair| pair[0].frame > pair[1].frame) {
            return Err(ClapError::RenderSettings);
        }
        let automation = params.iter().map(|edge| param_event(edge, time.frame, len));
        // Reject a bad block before taking any pending control edits off the queue.
        automation.clone().try_for_each(|event| event.map(|_| ()))?;
        self.audio.buffers.output.clear(0..len);
        if !self.audio.ready_to_process()? {
            self.ring = Ring::default();
            return Ok(false);
        }
        self.audio.buffers.events.clear();
        for _ in 0..PARAM_QUEUE {
            let Ok((id, value)) = self.params.pop() else {
                break;
            };
            self.audio
                .buffers
                .events
                .push(&ParamValueEvent::new(0, id, Pckn::match_all(), value));
        }
        for event in automation {
            self.audio.buffers.events.push(&event?);
        }

        self.audio.buffers.input.write_stereo(input);
        let (status, tail, restarted) = self.audio.block(time, 0..len, false)?;
        if restarted {
            self.ring = Ring::default();
        }
        let bus = &self.audio.buffers.output;
        let output = (0..len).map(|offset| bus.sample(offset));
        Ok(self.ring.update(status, tail, input, output, self.rate))
    }

    /// Reads a stereo frame of the last block by offset.
    ///
    /// # Panics
    /// Panics if `offset` is at least [`BLOCK_FRAMES`].
    pub fn sample(&self, offset: usize) -> [f32; 2] {
        self.audio.buffers.output.sample(offset)
    }

    /// Latency in sample frames, as reported at activation.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Returns a control handle that addresses just this instance.
    pub fn state_handle(&self) -> StateHandle {
        self.audio.state.clone()
    }
}

fn param_event(edge: &ParamEdge, start: usize, len: usize) -> Result<ParamValueEvent, ClapError> {
    let offset = edge
        .frame
        .checked_sub(start)
        .filter(|&offset| offset < len && edge.value.is_finite())
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or(ClapError::RenderSettings)?;
    let id = ClapId::from_raw(edge.id).ok_or(ClapError::UnknownParam(edge.id))?;
    Ok(ParamValueEvent::new(
        offset,
        id,
        Pckn::match_all(),
        edge.value,
    ))
}

#[derive(Default)]
struct Ring {
    input_age: Option<usize>,
    quiet: usize,
}

impl Ring {
    fn update(
        &mut self,
        status: ProcessStatus,
        tail: Option<TailLength>,
        input: &[[f32; 2]],
        output: impl Iterator<Item = [f32; 2]>,
        rate: u32,
    ) -> bool {
        let loud = |[left, right]: [f32; 2]| left.abs() > QUIET || right.abs() > QUIET;
        let len = input.len();
        self.input_age = input
            .iter()
            .copied()
            .rposition(loud)
            .map(|offset| len - offset)
            .or_else(|| self.input_age.map(|age| age.saturating_add(len)));
        let mut audible = false;
        for frame in output {
            if loud(frame) {
                self.quiet = 0;
                audible = true;
            } else {
                self.quiet = self.quiet.saturating_add(1);
            }
        }
        match (status, tail) {
            (ProcessStatus::Sleep, _) => false,
            (ProcessStatus::ContinueIfNotQuiet, _) => audible,
            (ProcessStatus::Tail, Some(TailLength::Finite(frames))) => {
                self.input_age.is_some_and(|age| age < frames as usize)
            }
            (ProcessStatus::Continue | ProcessStatus::Tail, _) => {
                self.quiet < (rate as usize).saturating_mul(2)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_status_checks_both_channels_and_the_whole_block() {
        let mut ring = Ring::default();
        let silence = [[0.0; 2]; 2];
        let output = [[0.0, -2.0 * QUIET], [0.0; 2]];
        let status = ProcessStatus::ContinueIfNotQuiet;
        assert!(ring.update(status, None, &silence, output.into_iter(), 100));
        assert!(!ring.update(status, None, &silence, silence.into_iter(), 100));
    }

    #[test]
    fn unknown_and_infinite_tails_use_the_output_quiet_window() {
        let status = ProcessStatus::Tail;
        let silence = [[0.0; 2]; 2];
        let output = [[2.0 * QUIET, 0.0], [0.0; 2]];
        for tail in [None, Some(TailLength::Infinite)] {
            let mut ring = Ring::default();
            assert!(ring.update(status, tail, &silence, output.into_iter(), 1));
            assert!(!ring.update(status, tail, &silence, silence.into_iter(), 1));
        }
    }
}
