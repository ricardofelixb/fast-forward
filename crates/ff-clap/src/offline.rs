use std::{
    fmt, io, mem,
    ops::Range,
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use clack_extensions::{
    note_ports::NoteDialects,
    params::PluginParams,
    tail::{PluginTail, TailLength},
};
use clack_host::events::EventFlags;
use clack_host::events::event_types::{
    MidiEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportEvent, TransportFlags,
};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};
use rtrb::Consumer;

use crate::{
    AUTOMATION_EVENTS, ClapError, ParamEdge, StateHandle,
    host::{Host, PROCESS, ParamOutput, RESTART, Signals, audio_call},
    owner::{AudioRestart, Message, Stopped},
    params::{PARAM_QUEUE, ParamChange},
};

/// Largest block requested by the CLAP host.
pub const BLOCK_FRAMES: usize = 64;

/// One scheduled instrument event on the absolute sample timeline.
#[derive(Clone, Copy, Debug)]
pub struct NoteEdge {
    /// Absolute mix frame.
    pub frame: usize,
    /// Identity shared by the matching on and off events.
    pub id: usize,
    /// MIDI key.
    pub key: u8,
    /// Note-on velocity, or `None` for a note-off.
    pub velocity: Option<u8>,
}

impl NoteEdge {
    pub(crate) fn push(
        self,
        events: &mut EventBuffer,
        dialect: NoteDialects,
        offset: u32,
    ) -> Result<(), ClapError> {
        if self.key > 127 || self.velocity.is_some_and(|vel| !(1..=127).contains(&vel)) {
            return Err(ClapError::RenderSettings);
        }
        if dialect == NoteDialects::CLAP {
            let id = i32::try_from(self.id).map_err(|_overflow| ClapError::RenderSettings)?;
            let address = Pckn::from_raw(0, 0, i16::from(self.key), id);
            if let Some(vel) = self.velocity {
                events.push(&NoteOnEvent::new(offset, address, f64::from(vel) / 127.0));
            } else {
                events.push(&NoteOffEvent::new(offset, address, 0.0));
            }
        } else {
            let (status, velocity) = self.velocity.map_or((0x80, 0), |vel| (0x90, vel));
            events.push(&MidiEvent::new(offset, 0, [status, self.key, velocity]));
        }
        Ok(())
    }
}

/// The transport at the start of a CLAP block.
#[derive(Clone, Copy, Debug)]
pub struct BlockTime {
    /// Monotonic audio frame, independent of the playhead.
    pub frame: usize,
    /// Project beat at this frame.
    pub beat: f64,
    /// Current tempo in BPM.
    pub tempo: f64,
    /// Whether the playhead is advancing.
    pub playing: bool,
}

/// An instrument's audio handle and reusable buffers.
pub struct OfflineInstrument {
    audio: AudioProcessor,
    dialect: NoteDialects,
    rate: u32,
    tail_start: Option<usize>,
    live_capacity: usize,
    params: Consumer<ParamChange>,
}

impl fmt::Debug for OfflineInstrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OfflineInstrument").finish_non_exhaustive()
    }
}

pub(crate) struct AudioProcessor {
    pub(crate) state: StateHandle,
    pub(crate) buffers: Buffers,
    live: Option<Processing>,
}

pub(crate) struct Processing {
    processor: Option<PluginAudioProcessor<Host>>,
    restart: AudioRestart,
}

pub(crate) type RetiringAudio = (Option<Stopped>, AudioRestart);

impl Processing {
    pub(crate) fn new(processor: Stopped, restart: AudioRestart) -> Self {
        Self {
            processor: Some(PluginAudioProcessor::Stopped(processor)),
            restart,
        }
    }

    pub(crate) fn start(&mut self) -> Result<(), ClapError> {
        let processor = self.processor.as_mut().expect("the plugin is active");
        if !processor.is_started() {
            audio_call(|| processor.start_processing().map(|_| ()))?;
        }
        Ok(())
    }

    pub(crate) fn stop(&mut self) {
        if let Some(processor) = &mut self.processor
            && processor.is_started()
        {
            let _stopped = audio_call(|| processor.stop_processing().map(|_| ()));
        }
    }

    fn take_stopped(&mut self) -> Option<Stopped> {
        self.stop();
        self.processor.take().map(|processor| {
            let PluginAudioProcessor::Stopped(stopped) = processor else {
                unreachable!("the audio owner has stopped processing");
            };
            stopped
        })
    }

    pub(crate) fn retire(mut self) -> RetiringAudio {
        (self.take_stopped(), self.restart)
    }

    pub(crate) fn ready_to_process(&mut self, signals: &Signals) -> Result<bool, ClapError> {
        if self.processor.is_none() {
            let Some(result) = self.restart.resume() else {
                return Ok(false);
            };
            self.processor = Some(PluginAudioProcessor::Stopped(result?));
        }
        if signals
            .processing_requests
            .fetch_and(!RESTART, Ordering::AcqRel)
            & RESTART
            != 0
        {
            let processor = self.take_stopped().expect("audio has the processor");
            self.restart.quiesced(processor);
            return Ok(false);
        }
        self.start()?;
        Ok(true)
    }
}

impl AudioProcessor {
    pub(crate) fn new(
        state: StateHandle,
        live: Option<Processing>,
        capacity: usize,
        input: &[usize],
        output: &[usize],
    ) -> Self {
        Self {
            state,
            buffers: Buffers {
                events: EventBuffer::with_capacity(capacity),
                input: Buses::new(input),
                output: Buses::new(output),
            },
            live,
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(live) = &mut self.live {
            live.stop();
        } else {
            let _stopped = self
                .state
                .owner
                .request(|reply| Message::StopOffline(self.state.token, reply));
        }
    }

    pub(crate) fn ready_to_process(&mut self) -> Result<bool, ClapError> {
        // The owner services offline restarts synchronously when processing a block.
        match &mut self.live {
            Some(live) => live.ready_to_process(&self.state.signals),
            None => Ok(true),
        }
    }

    fn wait_for_restart(&mut self) -> Result<(), ClapError> {
        let deadline = Instant::now() + RESTART_WAIT;
        while !self.ready_to_process()? {
            if Instant::now() >= deadline {
                return Err(restart_timeout());
            }
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
}

pub(crate) const RESTART_WAIT: Duration = Duration::from_millis(250);

pub(crate) fn restart_timeout() -> ClapError {
    ClapError::Owner(io::Error::new(
        io::ErrorKind::TimedOut,
        "CLAP restart timed out",
    ))
}

impl OfflineInstrument {
    pub(crate) fn new(
        audio: AudioProcessor,
        dialect: NoteDialects,
        rate: u32,
        capacity: usize,
        params: Consumer<ParamChange>,
    ) -> Self {
        Self {
            audio,
            dialect,
            rate,
            tail_start: None,
            live_capacity: capacity,
            params,
        }
    }

    /// Returns a control handle that addresses just this instance.
    pub fn state_handle(&self) -> StateHandle {
        self.audio.state.clone()
    }

    /// Number of state revisions loaded into this instance after preparation.
    pub fn state_loads(&self) -> u64 {
        self.audio.state.signals.state_loads.load(Ordering::Acquire)
    }

    /// Whether live note gates share one address per MIDI key.
    pub fn uses_midi1(&self) -> bool {
        self.dialect == NoteDialects::MIDI
    }

    /// Stops a live processor in the symbolic audio role before returning it to the owner.
    pub fn stop(&mut self) {
        self.audio.stop();
    }

    /// Processes `[start, start + len)` with time-ordered note and parameter edges.
    /// Consumes up to [`AUTOMATION_EVENTS`] due parameter edges from `params`.
    /// Pass the remaining slice to the next block, where overdue edges use offset zero.
    /// Returns whether the plugin still needs processing even if its output is quiet.
    ///
    /// # Errors
    /// Returns an error if the block or an event is invalid, or the plugin fails to process.
    pub fn process(
        &mut self,
        start: usize,
        len: usize,
        edges: &[NoteEdge],
        params: &mut &[ParamEdge],
        tempo: f64,
    ) -> Result<bool, ClapError> {
        if !self.audio.ready_to_process()? {
            self.tail_start = None;
            self.audio.wait_for_restart()?;
        }
        let time = BlockTime {
            frame: start,
            beat: start as f64 / f64::from(self.rate) * tempo / 60.0,
            tempo,
            playing: true,
        };
        self.block(time, 0, len, edges, params, false)
    }

    /// Processes part of a live span into its preallocated source cache.
    /// A reset block advances the plugin's clock and contributes silence.
    /// Queued parameter changes still apply after the reset. Parameter slices
    /// advance as in [`Self::process`] only when the plugin processes the block.
    /// Returns `false` for a silent block while the owner reactivates the instrument.
    /// The old processor's note gates are gone and the block's edges were not delivered.
    ///
    /// # Errors
    /// Returns an error if the block exceeds capacity or fails to process.
    pub fn process_live(
        &mut self,
        time: BlockTime,
        offset: usize,
        len: usize,
        edges: &[NoteEdge],
        params: &mut &[ParamEdge],
        reset: bool,
    ) -> Result<bool, ClapError> {
        // Live callers must never let EventBuffer grow. Its reserved capacity
        // covers live_capacity note events plus the parameter queue and automation.
        if edges.len() > self.live_capacity || len == 0 || offset.saturating_add(len) > BLOCK_FRAMES
        {
            return Err(ClapError::RenderSettings);
        }
        if !self.audio.ready_to_process()? {
            self.tail_start = None;
            self.audio.buffers.output.clear(offset..offset + len);
            return Ok(false);
        }
        self.block(time, offset, len, edges, params, reset)
            .map(|_| true)
    }

    fn block(
        &mut self,
        time: BlockTime,
        offset: usize,
        len: usize,
        edges: &[NoteEdge],
        params: &mut &[ParamEdge],
        reset: bool,
    ) -> Result<bool, ClapError> {
        if len == 0 || offset.saturating_add(len) > BLOCK_FRAMES {
            return Err(ClapError::RenderSettings);
        }
        let start = time.frame;
        let span = offset..offset + len;
        let (due, remaining) = params.split_at(
            params
                .iter()
                .take(AUTOMATION_EVENTS)
                .take_while(|edge| edge.frame < start.saturating_add(len))
                .count(),
        );
        if edges.windows(2).any(|pair| pair[0].frame > pair[1].frame)
            || due.windows(2).any(|pair| pair[0].frame > pair[1].frame)
        {
            return Err(ClapError::RenderSettings);
        }
        self.audio.buffers.events.clear();
        let mut automation = due.iter().copied().peekable();
        for edge in edges {
            let offset = edge
                .frame
                .checked_sub(start)
                .filter(|&offset| offset < len)
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or(ClapError::RenderSettings)?;
            while automation
                .peek()
                .is_some_and(|param| param.frame <= edge.frame)
            {
                let param = automation.next().expect("peek found an edge");
                self.push_param(param, start, len)?;
            }
            edge.push(&mut self.audio.buffers.events, self.dialect, offset)?;
        }
        for param in automation {
            self.push_param(param, start, len)?;
        }
        // Validate first. A one-off edit wins over automation at offset zero,
        // but still goes before notes so it affects their attack.
        let queued_at = due.partition_point(|edge| edge.frame <= start);
        self.audio.buffers.output.clear(span.clone());
        let (status, tail, restarted) =
            self.audio
                .block_with_params(time, span.clone(), reset, &mut self.params, queued_at)?;
        *params = remaining;
        if restarted {
            self.tail_start = None;
        }
        if reset {
            self.audio.buffers.output.clear(span);
        }
        if status != ProcessStatus::Tail {
            self.tail_start = None;
            return Ok(status == ProcessStatus::Continue);
        }
        if let Some(edge) = edges.last() {
            self.tail_start = Some(edge.frame);
        }
        let onset = *self.tail_start.get_or_insert(start);
        Ok(match tail {
            Some(TailLength::Finite(samples)) => {
                start.saturating_add(len) < onset.saturating_add(samples as usize)
            }
            Some(TailLength::Infinite) | None => true,
        })
    }

    fn push_param(
        &mut self,
        mut param: ParamEdge,
        start: usize,
        len: usize,
    ) -> Result<(), ClapError> {
        param.frame = param.frame.max(start);
        self.audio.buffers.events.push(&param.event(start, len)?);
        Ok(())
    }

    /// Reads a stereo frame of the most recently processed block by offset.
    ///
    /// # Panics
    /// Panics if `offset` is at least [`BLOCK_FRAMES`].
    pub fn sample(&self, offset: usize) -> [f32; 2] {
        self.audio.buffers.output.sample(offset)
    }
}

#[derive(Default)]
pub(crate) struct Buffers {
    pub(crate) events: EventBuffer,
    pub(crate) input: Buses,
    pub(crate) output: Buses,
}

// Keep the CLAP port indices and channel counts. Unconnected inputs read silence
// and unconnected outputs write to scratch buffers.
pub(crate) struct Buses {
    ports: AudioPorts,
    samples: Vec<Vec<[f32; BLOCK_FRAMES]>>,
}

impl Default for Buses {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl Buses {
    fn new(channels: &[usize]) -> Self {
        Self {
            ports: AudioPorts::with_capacity(channels.iter().sum(), channels.len()),
            samples: channels
                .iter()
                .map(|&count| vec![[0.0; BLOCK_FRAMES]; count])
                .collect(),
        }
    }

    pub(crate) fn clear(&mut self, span: Range<usize>) {
        for channel in self.samples.iter_mut().flatten() {
            channel[span.clone()].fill(0.0);
        }
    }

    pub(crate) fn write_stereo(&mut self, input: &[[f32; 2]]) {
        for (offset, &[left, right]) in input.iter().enumerate() {
            self.samples[0][0][offset] = left;
            self.samples[0][1][offset] = right;
        }
    }

    pub(crate) fn sample(&self, offset: usize) -> [f32; 2] {
        [self.samples[0][0][offset], self.samples[0][1][offset]]
    }

    fn inputs(&mut self, span: Range<usize>) -> InputAudioBuffers<'_> {
        if self.samples.is_empty() {
            return InputAudioBuffers::empty();
        }
        self.ports
            .with_input_buffers(self.samples.iter_mut().map(|port| {
                AudioPortBuffer {
                    latency: 0,
                    channels: AudioPortBufferType::f32_input_only(
                        port.iter_mut()
                            .map(|data| InputChannel::variable(&mut data[span.clone()])),
                    ),
                }
            }))
    }

    fn outputs(&mut self, span: Range<usize>) -> OutputAudioBuffers<'_> {
        self.ports
            .with_output_buffers(self.samples.iter_mut().map(|port| AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    port.iter_mut().map(|data| &mut data[span.clone()]),
                ),
            }))
    }
}

pub(crate) type BlockResult = (ProcessStatus, Option<TailLength>, bool);

pub(crate) struct RenderBlock {
    pub(crate) buffers: Buffers,
    pub(crate) time: BlockTime,
    pub(crate) span: Range<usize>,
    pub(crate) reset: bool,
}

impl AudioProcessor {
    pub(crate) fn block_with_params(
        &mut self,
        time: BlockTime,
        span: Range<usize>,
        reset: bool,
        params: &mut Consumer<ParamChange>,
        queued_at: usize,
    ) -> Result<BlockResult, ClapError> {
        let signals = &self.state.signals;
        let mut drained = signals.params_drained.load(Ordering::Relaxed);
        let mut inserted = 0;
        for _ in 0..PARAM_QUEUE {
            let Ok((id, value)) = params.pop() else { break };
            drained += 1;
            if drained > signals.params_superseded.load(Ordering::Acquire) {
                self.buffers.events.insert(
                    &ParamValueEvent::new(0, id, Pckn::match_all(), value),
                    queued_at + inserted,
                );
                inserted += 1;
            }
        }
        let result = self.block(time, span, reset);
        let signals = &self.state.signals;
        if result.is_err() && inserted != 0 {
            signals.params_failed.store(drained, Ordering::Relaxed);
        }
        signals.params_drained.store(drained, Ordering::Release);
        result
    }

    fn block(
        &mut self,
        time: BlockTime,
        span: Range<usize>,
        reset: bool,
    ) -> Result<BlockResult, ClapError> {
        if let Some(live) = &mut self.live {
            let (status, tail) =
                live.block(&self.state.signals, &mut self.buffers, time, span, reset)?;
            return Ok((status, tail, false));
        }
        // Move the reusable storage, not any borrowed CLAP buffers, across threads.
        let block = RenderBlock {
            buffers: mem::take(&mut self.buffers),
            time,
            span,
            reset,
        };
        let (buffers, result) = self
            .state
            .owner
            .request(|reply| Message::Render(self.state.token, block, reply))?;
        self.buffers = buffers;
        result
    }
}

impl Processing {
    pub(crate) fn block(
        &mut self,
        signals: &Signals,
        buffers: &mut Buffers,
        time: BlockTime,
        span: Range<usize>,
        reset: bool,
    ) -> Result<(ProcessStatus, Option<TailLength>), ClapError> {
        let transport = transport(time);
        let processor = self.processor.as_mut().ok_or(ClapError::RenderSettings)?;
        Ok(audio_call(|| -> Result<_, PluginInstanceError> {
            let processor = processor.as_started_mut()?;
            if reset {
                processor.reset();
            }
            signals
                .processing_requests
                .fetch_and(!PROCESS, Ordering::AcqRel);
            let mut output_events = ParamOutput(signals);
            let mut events = OutputEvents::from_buffer(&mut output_events);
            if let Some(request) = signals.pending_flush() {
                let mut handle = processor.plugin_handle();
                if let Some(params) = handle.get_extension::<PluginParams>() {
                    params.flush_active(&mut handle, &InputEvents::empty(), &mut events);
                }
                signals.complete_flush(request);
            }
            let status = processor.process(
                &buffers.input.inputs(span.clone()),
                &mut buffers.output.outputs(span),
                &InputEvents::from_buffer(&buffers.events),
                &mut events,
                Some(time.frame as u64),
                Some(&transport),
            )?;
            let tail = if status == ProcessStatus::Tail {
                let handle = processor.plugin_handle();
                handle
                    .get_extension::<PluginTail>()
                    .map(|tail| tail.get(&handle))
            } else {
                None
            };
            Ok((status, tail))
        })?)
    }
}

impl Drop for AudioProcessor {
    fn drop(&mut self) {
        let audio = self.live.take().map(Processing::retire);
        let (done, wait) = mpsc::sync_channel(0);
        if self
            .state
            .owner
            .send(Message::Dispose(self.state.token, audio, done))
            .is_ok()
        {
            let _done = wait.recv();
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the bar number is floored and fits the project timeline"
)]
fn transport(time: BlockTime) -> TransportEvent {
    let BlockTime {
        beat: beats,
        tempo,
        playing,
        ..
    } = time;
    let seconds = beats * 60.0 / tempo;
    // Fast Forward's timeline uses fixed 4/4 bars.
    let bar = (beats / 4.0).floor();
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags: TransportFlags::HAS_TEMPO
            | TransportFlags::HAS_SECONDS_TIMELINE
            | TransportFlags::HAS_BEATS_TIMELINE
            | TransportFlags::HAS_TIME_SIGNATURE
            | if playing {
                TransportFlags::IS_PLAYING
            } else {
                TransportFlags::empty()
            },
        song_pos_beats: beats.into(),
        song_pos_seconds: seconds.into(),
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::default(),
        loop_end_beats: BeatTime::default(),
        loop_start_seconds: SecondsTime::default(),
        loop_end_seconds: SecondsTime::default(),
        bar_start: (bar * 4.0).into(),
        bar_number: bar as i32,
        time_signature_numerator: 4,
        time_signature_denominator: 4,
    }
}
