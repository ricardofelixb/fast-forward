use std::{fmt, sync::mpsc};

use clack_extensions::{
    note_ports::NoteDialects,
    tail::{PluginTail, TailLength},
};
use clack_host::events::EventFlags;
use clack_host::events::event_types::{
    MidiEvent, NoteOffEvent, NoteOnEvent, TransportEvent, TransportFlags,
};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};

use crate::{
    ClapError,
    host::{Host, audio_call},
    owner::Message,
};

/// Largest block requested by the offline instrument host.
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

/// An instrument's audio handle and reusable buffers, independent of any live instance.
pub struct OfflineInstrument {
    owner: mpsc::Sender<Message>,
    token: u64,
    processor: Option<PluginAudioProcessor<Host>>,
    dialect: NoteDialects,
    ports: AudioPorts,
    events: EventBuffer,
    samples: [[f32; BLOCK_FRAMES]; 2],
    rate: u32,
    tail_start: Option<usize>,
}

impl fmt::Debug for OfflineInstrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OfflineInstrument").finish_non_exhaustive()
    }
}

impl OfflineInstrument {
    pub(crate) fn new(
        owner: mpsc::Sender<Message>,
        token: u64,
        processor: StoppedPluginAudioProcessor<Host>,
        dialect: NoteDialects,
        rate: u32,
    ) -> Result<Self, ClapError> {
        let mut processor = PluginAudioProcessor::Stopped(processor);
        let started = audio_call(|| processor.start_processing().map(|_| ()));
        let instrument = Self {
            owner,
            token,
            processor: Some(processor),
            dialect,
            ports: AudioPorts::with_capacity(2, 1),
            events: EventBuffer::new(),
            samples: [[0.0; BLOCK_FRAMES]; 2],
            rate,
            tail_start: None,
        };
        started?;
        Ok(instrument)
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
        if !(1..=BLOCK_FRAMES).contains(&len) {
            return Err(ClapError::RenderSettings);
        }
        self.events.clear();
        for edge in edges {
            let offset = edge
                .frame
                .checked_sub(start)
                .filter(|&offset| offset < len)
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or(ClapError::RenderSettings)?;
            edge.push(&mut self.events, self.dialect, offset)?;
        }
        for channel in &mut self.samples {
            channel[..len].fill(0.0);
        }
        let mut output = self.ports.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(
                self.samples.iter_mut().map(|channel| &mut channel[..len]),
            ),
        }]);
        let transport = transport(start, self.rate, tempo);
        let processor = self.processor.as_mut().ok_or(ClapError::RenderSettings)?;
        let (status, tail) = audio_call(|| -> Result<_, PluginInstanceError> {
            let processor = processor.as_started_mut()?;
            let status = processor.process(
                &InputAudioBuffers::empty(),
                &mut output,
                &InputEvents::from_buffer(&self.events),
                &mut OutputEvents::void(),
                Some(start as u64),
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
        })?;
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

impl Drop for OfflineInstrument {
    fn drop(&mut self) {
        if let Some(mut processor) = self.processor.take() {
            if processor.is_started() {
                let _stopped = audio_call(|| processor.stop_processing().map(|_| ()));
            }
            let PluginAudioProcessor::Stopped(processor) = processor else {
                unreachable!("the audio owner has stopped processing");
            };
            let (done, wait) = mpsc::sync_channel(0);
            if self
                .owner
                .send(Message::Dispose(self.token, processor, done))
                .is_ok()
            {
                let _done = wait.recv();
            }
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "transport positions use floating-point seconds"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the bar number is floored and fits the project timeline"
)]
fn transport(frame: usize, rate: u32, tempo: f64) -> TransportEvent {
    let seconds = frame as f64 / f64::from(rate);
    // Fast Forward's timeline uses fixed 4/4 bars.
    let beats = seconds * tempo / 60.0;
    let bar = (beats / 4.0).floor();
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags: TransportFlags::HAS_TEMPO
            | TransportFlags::HAS_SECONDS_TIMELINE
            | TransportFlags::HAS_BEATS_TIMELINE
            | TransportFlags::HAS_TIME_SIGNATURE
            | TransportFlags::IS_PLAYING,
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
