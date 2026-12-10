use std::{
    fmt, io,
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
    ClapError, StateHandle,
    host::{Host, PROCESS, ParamOutput, RESTART, audio_call},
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
    ports: AudioPorts,
    samples: [[f32; BLOCK_FRAMES]; 2],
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
    pub(crate) events: EventBuffer,
    processor: Option<PluginAudioProcessor<Host>>,
    restart: Option<AudioRestart>,
}

impl AudioProcessor {
    pub(crate) fn new(
        state: StateHandle,
        processor: Stopped,
        restart: AudioRestart,
        capacity: usize,
    ) -> Self {
        Self {
            state,
            events: EventBuffer::with_capacity(capacity),
            processor: Some(PluginAudioProcessor::Stopped(processor)),
            restart: Some(restart),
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

    pub(crate) fn ready_to_process(&mut self) -> Result<bool, ClapError> {
        if self.processor.is_none() {
            let restart = self
                .restart
                .as_mut()
                .expect("audio owns its restart exchange");
            let Some(result) = restart.resume() else {
                return Ok(false);
            };
            self.processor = Some(PluginAudioProcessor::Stopped(result?));
        }
        if self
            .state
            .signals
            .processing_requests
            .fetch_and(!RESTART, Ordering::AcqRel)
            & RESTART
            != 0
        {
            let processor = self.take_stopped().expect("audio has the processor");
            self.restart
                .as_mut()
                .expect("audio owns its restart exchange")
                .quiesced(processor);
            return Ok(false);
        }
        self.start()?;
        Ok(true)
    }

    pub(crate) fn wait_for_restart(&mut self) -> Result<(), ClapError> {
        // Render workers must not advance the clock or lose a block while waiting.
        let deadline = Instant::now() + Duration::from_millis(250);
        while !self.ready_to_process()? {
            if Instant::now() >= deadline {
                return Err(ClapError::Owner(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "CLAP restart timed out",
                )));
            }
            thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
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
            ports: AudioPorts::with_capacity(2, 1),
            samples: [[0.0; BLOCK_FRAMES]; 2],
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

    /// Whether live note gates share one address per MIDI key.
    pub fn uses_midi1(&self) -> bool {
        self.dialect == NoteDialects::MIDI
    }

    /// Stops a live processor in the symbolic audio role before returning it to the owner.
    pub fn stop(&mut self) {
        self.audio.stop();
    }

    /// Processes `[start, start + len)` with time-ordered note edges within that span.
    /// Returns whether the plugin still needs processing even if its output is quiet.
    ///
    /// # Errors
    /// Returns an error if the block or an event is invalid, or the plugin fails to process.
    pub fn process(
        &mut self,
        start: usize,
        len: usize,
        edges: &[NoteEdge],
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
        self.block(time, 0, len, edges, false)
    }

    /// Processes part of a live span into its preallocated source cache.
    /// A reset block advances the plugin's clock and contributes silence.
    /// Queued parameter changes still apply after the reset.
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
        reset: bool,
    ) -> Result<bool, ClapError> {
        // Live callers must never let EventBuffer grow. Its reserved capacity
        // covers live_capacity note events plus the parameter queue.
        if edges.len() > self.live_capacity || len == 0 || offset.saturating_add(len) > BLOCK_FRAMES
        {
            return Err(ClapError::RenderSettings);
        }
        if !self.audio.ready_to_process()? {
            self.tail_start = None;
            for channel in &mut self.samples {
                channel[offset..offset + len].fill(0.0);
            }
            return Ok(false);
        }
        self.block(time, offset, len, edges, reset).map(|_| true)
    }

    fn block(
        &mut self,
        time: BlockTime,
        offset: usize,
        len: usize,
        edges: &[NoteEdge],
        reset: bool,
    ) -> Result<bool, ClapError> {
        if len == 0 || offset.saturating_add(len) > BLOCK_FRAMES {
            return Err(ClapError::RenderSettings);
        }
        let start = time.frame;
        let span = offset..offset + len;
        self.audio.events.clear();
        for edge in edges {
            let offset = edge
                .frame
                .checked_sub(start)
                .filter(|&offset| offset < len)
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or(ClapError::RenderSettings)?;
            edge.push(&mut self.audio.events, self.dialect, offset)?;
        }
        // Validate the note list before taking edits out of the queue.
        let signals = &self.audio.state.signals;
        let mut drained = signals.params_drained.load(Ordering::Relaxed);
        let mut inserted = 0;
        for _ in 0..PARAM_QUEUE {
            let Ok((id, value)) = self.params.pop() else {
                break;
            };
            drained += 1;
            if drained > signals.params_superseded.load(Ordering::Acquire) {
                self.audio.events.insert(
                    &ParamValueEvent::new(0, id, Pckn::match_all(), value),
                    inserted,
                );
                inserted += 1;
            }
        }
        for channel in &mut self.samples {
            channel[span.clone()].fill(0.0);
        }
        let mut output = self.ports.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(
                self.samples
                    .iter_mut()
                    .map(|channel| &mut channel[span.clone()]),
            ),
        }]);
        let result = self
            .audio
            .block(time, &InputAudioBuffers::empty(), &mut output, reset);
        let signals = &self.audio.state.signals;
        if result.is_err() && inserted != 0 {
            signals.params_failed.store(drained, Ordering::Relaxed);
        }
        signals.params_drained.store(drained, Ordering::Release);
        let (status, tail) = result?;
        if reset {
            for channel in &mut self.samples {
                channel[span.clone()].fill(0.0);
            }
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

    /// Reads a stereo frame of the most recently processed block by offset.
    ///
    /// # Panics
    /// Panics if `offset` is at least [`BLOCK_FRAMES`].
    pub fn sample(&self, offset: usize) -> [f32; 2] {
        [self.samples[0][offset], self.samples[1][offset]]
    }
}

impl AudioProcessor {
    pub(crate) fn block(
        &mut self,
        time: BlockTime,
        input: &InputAudioBuffers<'_>,
        output: &mut OutputAudioBuffers<'_>,
        reset: bool,
    ) -> Result<(ProcessStatus, Option<TailLength>), ClapError> {
        let transport = transport(time);
        let processor = self.processor.as_mut().ok_or(ClapError::RenderSettings)?;
        Ok(audio_call(|| -> Result<_, PluginInstanceError> {
            let processor = processor.as_started_mut()?;
            if reset {
                processor.reset();
            }
            let signals = &self.state.signals;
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
                input,
                output,
                &InputEvents::from_buffer(&self.events),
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
        let processor = self.take_stopped();
        let restart = self
            .restart
            .take()
            .expect("audio owns its restart exchange");
        let (done, wait) = mpsc::sync_channel(0);
        if self
            .state
            .owner
            .send(Message::Dispose(self.state.token, processor, restart, done))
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
