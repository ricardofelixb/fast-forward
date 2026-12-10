use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfoBuffer, AudioPortType, PluginAudioPorts,
};
use clack_extensions::note_ports::{NoteDialects, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::render::{PluginRender, RenderMode};
use clack_host::prelude::*;

use crate::{ClapError as Error, Instance, NoteEdge};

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
    pub(crate) fn effect_layout(&mut self) -> Result<[Vec<usize>; 2], Error> {
        let plugin = self.0.plugin_handle();
        let audio = plugin
            .get_extension::<PluginAudioPorts>()
            .ok_or(Error::EffectLayout)?;
        let mut info = AudioPortInfoBuffer::new();
        let mut channels = |input| {
            let count = audio.count(&plugin, input);
            if count == 0 {
                return Err(Error::EffectLayout);
            }
            (0..count)
                .map(|index| {
                    let port = audio
                        .get(&plugin, index, input, &mut info)
                        .ok_or(Error::EffectLayout)?;
                    // CLAP puts the main port at index zero.
                    if (index == 0) != port.flags.contains(AudioPortFlags::IS_MAIN)
                        || (index == 0 && !main_stereo(&port))
                    {
                        return Err(Error::EffectLayout);
                    }
                    Ok(port.channel_count as usize)
                })
                .collect()
        };
        Ok([channels(true)?, channels(false)?])
    }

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
        let events = note.events(dialect)?;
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
        let plugin = self.0.plugin_handle();
        if let Some(render) = plugin.get_extension::<PluginRender>() {
            if render.has_realtime_requirement(&plugin) {
                return Err(Error::RealtimeOnly);
            }
            render
                .set(&plugin, RenderMode::Offline)
                .map_err(Error::OfflineMode)?;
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
            || !audio
                .get(&plugin, 0, false, &mut info)
                .is_some_and(|port| main_stereo(&port))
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

fn main_stereo(port: &clack_extensions::audio_ports::AudioPortInfo<'_>) -> bool {
    port.flags.contains(AudioPortFlags::IS_MAIN)
        && port.channel_count == 2
        && port
            .port_type
            .is_none_or(|kind| kind == AudioPortType::STEREO)
}

impl Note {
    fn events(self, dialect: NoteDialects) -> Result<EventBuffer, Error> {
        let mut events = EventBuffer::with_capacity(2);
        for (frame, velocity) in [(self.on, Some(self.velocity)), (self.off, None)] {
            NoteEdge {
                frame: frame as usize,
                id: 0,
                key: self.key,
                velocity,
            }
            .push(&mut events, dialect, frame)?;
        }
        Ok(events)
    }
}
