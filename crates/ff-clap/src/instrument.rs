use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfoBuffer, AudioPortType, PluginAudioPorts,
};
use clack_extensions::note_ports::{NoteDialects, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::render::{PluginRender, RenderMode};
use clack_host::events::event_types::{MidiEvent, NoteOffEvent, NoteOnEvent};
use clack_host::prelude::*;

use crate::{ClapError as Error, Instance};

/// One note on channel 1 of the instrument's only note input.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    /// MIDI key number (0–127).
    pub key: u8,
    /// Note-on velocity (1–127).
    pub velocity: u8,
    /// Note-on sample offset in the block.
    pub on: u32,
    /// Note-off sample offset, strictly after `on` and inside the block.
    pub off: u32,
}

impl Instance {
    /// Renders one block to left and right f32 samples, including note release.
    ///
    /// # Errors
    /// Returns an error for invalid settings, unsupported ports or dialects,
    /// or a failure during activation or processing.
    pub fn render_note(
        &mut self,
        sample_rate: f64,
        frames: u32,
        note: Note,
    ) -> Result<[Vec<f32>; 2], Error> {
        if !sample_rate.is_finite()
            || sample_rate <= 0.0
            || note.key > 127
            || !(1..=127).contains(&note.velocity)
            || note.on >= note.off
            || note.off >= frames
        {
            return Err(Error::RenderSettings);
        }
        let dialect = self.instrument_dialect()?;
        let mut samples = [vec![0.0; frames as usize], vec![0.0; frames as usize]];
        let mut ports = AudioPorts::with_capacity(2, 1);
        let events = note.events(dialect);
        let config = PluginAudioConfiguration {
            sample_rate,
            min_frames_count: frames,
            max_frames_count: frames,
        };
        self.with_audio(config, |processor| {
            let mut output = ports.with_output_buffers([AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    samples.iter_mut().map(Vec::as_mut_slice),
                ),
            }]);
            processor.process(
                &InputAudioBuffers::empty(),
                &mut output,
                &InputEvents::from_buffer(&events),
                &mut OutputEvents::void(),
                None,
                None,
            )?;
            Ok(())
        })?;
        Ok(samples)
    }

    pub(crate) fn offline_mode(&mut self) -> Result<(), Error> {
        let mut plugin = self.0.plugin_handle();
        if let Some(render) = plugin.get_extension::<PluginRender>() {
            if render.has_realtime_requirement(&plugin) {
                return Err(Error::RealtimeOnly);
            }
            render
                .set(&mut plugin, RenderMode::Offline)
                .map_err(|_| Error::OfflineMode)?;
        }
        Ok(())
    }

    pub(crate) fn instrument_dialect(&mut self) -> Result<NoteDialects, Error> {
        let plugin = self.0.plugin_handle();
        let audio = plugin
            .get_extension::<PluginAudioPorts>()
            .ok_or(Error::AudioLayout)?;
        let mut info = AudioPortInfoBuffer::new();
        if audio.count(&plugin, true) != 0
            || audio.count(&plugin, false) != 1
            || !audio.get(&plugin, 0, false, &mut info).is_some_and(|port| {
                port.flags.contains(AudioPortFlags::IS_MAIN)
                    && port.channel_count == 2
                    && port
                        .port_type
                        .is_none_or(|kind| kind == AudioPortType::STEREO)
            })
        {
            return Err(Error::AudioLayout);
        }
        let notes = plugin
            .get_extension::<PluginNotePorts>()
            .ok_or(Error::NoteLayout)?;
        if notes.count(&plugin, true) != 1 {
            return Err(Error::NoteLayout);
        }
        let mut info = NotePortInfoBuffer::new();
        let port = notes
            .get(&plugin, 0, true, &mut info)
            .ok_or(Error::NoteLayout)?;
        let supported = port.supported_dialects & (NoteDialects::CLAP | NoteDialects::MIDI);
        if let Some(preferred) = port
            .preferred_dialect
            .map(NoteDialects::from)
            .filter(|preferred| supported.contains(*preferred))
        {
            Ok(preferred)
        } else if supported.contains(NoteDialects::CLAP) {
            Ok(NoteDialects::CLAP)
        } else if supported.contains(NoteDialects::MIDI) {
            Ok(NoteDialects::MIDI)
        } else {
            Err(Error::NoteLayout)
        }
    }
}

impl Note {
    fn events(self, dialect: NoteDialects) -> EventBuffer {
        let mut events = EventBuffer::with_capacity(2);
        if dialect == NoteDialects::CLAP {
            let address = Pckn::new(0u16, 0u16, u16::from(self.key), 0u32);
            events.push(&NoteOnEvent::new(
                self.on,
                address,
                f64::from(self.velocity) / 127.0,
            ));
            events.push(&NoteOffEvent::new(self.off, address, 0.0));
        } else {
            events.push(&MidiEvent::new(self.on, 0, [0x90, self.key, self.velocity]));
            events.push(&MidiEvent::new(self.off, 0, [0x80, self.key, 0]));
        }
        events
    }
}
