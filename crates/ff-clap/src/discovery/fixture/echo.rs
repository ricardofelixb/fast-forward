use std::{
    cell::Cell,
    ffi::CStr,
    fmt::{self, Write as _},
    io::{Read, Write},
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

use clack_extensions::{
    audio_ports::{
        AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts,
        PluginAudioPortsImpl,
    },
    latency::{PluginLatency, PluginLatencyImpl},
    params::{
        ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, PluginAudioProcessorParams,
        PluginMainThreadParams, PluginParams,
    },
    preset_discovery::{PluginPresetLoad, PluginPresetLoadImpl, preset_data::Location},
    render::{PluginRender, PluginRenderImpl, RenderMode},
    state::{PluginState, PluginStateImpl},
    tail::{PluginTail, PluginTailImpl, TailLength},
    thread_check::HostThreadCheck,
};
use clack_plugin::{
    entry::prelude::{HostInfo, PluginInstance},
    events::event_types::ParamValueEvent,
    prelude::*,
    stream::{InputStream, OutputStream},
    utils::Cookie,
};

use super::{FIXTURE_FAIL_LOAD, FIXTURE_STOPS, gui::fixture_gui, presets};
use crate::test_editor::{Call, call};

const FAILURE: PluginError = PluginError::Message("echo fixture rejected the host call");
const LATENCY: usize = 32;
const PARAMS: [(ClapId, &[u8], f64); 2] = [
    (ClapId::new(1), b"Feedback", 0.9),
    (ClapId::new(2), b"Mix", 1.0),
];
static EDIT: AtomicU64 = AtomicU64::new(u64::MAX);

/// Counts initialized echo fixture instances that have not been destroyed.
pub static FIXTURE_LIVE_ECHOES: AtomicU32 = AtomicU32::new(0);

/// Simulates a Feedback edit on the test echo that next processes audio.
pub fn fixture_edit_feedback(value: f64) {
    if (0.0..=PARAMS[0].2).contains(&value) {
        EDIT.store(value.to_bits(), Ordering::Release);
    }
}

pub(super) fn instance<'a>(
    host: HostInfo<'a>,
    descriptor: &'a PluginDescriptor,
    id: &CStr,
) -> PluginInstance<'a> {
    let variant = match id.to_bytes() {
        b"ff.effect.latency" => Variant::Latency,
        b"ff.effect.gui" => Variant::Gui,
        b"ff.effect.endless" => Variant::Endless,
        b"ff.effect.mono" => Variant::Mono,
        b"ff.effect.folder" => Variant::Folder,
        _ => Variant::Plain,
    };
    PluginInstance::new::<Echo>(
        host,
        descriptor,
        move |_| {
            FIXTURE_LIVE_ECHOES.fetch_add(1, Ordering::Relaxed);
            Ok(Controls {
                values: [const { AtomicU64::new(0.5_f64.to_bits()) }; 2],
                variant,
            })
        },
        |host, controls| Ok(Main(controls, Cell::new(RenderMode::Realtime), host)),
    )
}

struct Echo;

#[derive(PartialEq, Eq)]
enum Variant {
    Plain,
    Folder,
    Latency,
    Gui,
    Endless,
    Mono,
}

struct Controls {
    values: [AtomicU64; 2],
    variant: Variant,
}

impl Drop for Controls {
    fn drop(&mut self) {
        FIXTURE_LIVE_ECHOES.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Main<'a>(&'a Controls, Cell<RenderMode>, HostMainThreadHandle<'a>);
struct Processor<'a> {
    controls: &'a Controls,
    host: HostSharedHandle<'a>,
    offline: bool,
    delay: Vec<[f32; 2]>,
    latency: [[f32; 2]; LATENCY],
    frame: usize,
    fed: bool,
}

impl Controls {
    fn apply(&self, event: &ParamValueEvent) {
        if let Some((index, (_, _, max))) = PARAMS
            .iter()
            .enumerate()
            .find(|(_, (id, _, _))| Some(*id) == event.param_id())
            && (0.0..=*max).contains(&event.value())
        {
            self.values[index].store(event.value().to_bits(), Ordering::Release);
        }
    }

    fn flush(&self, input: &InputEvents<'_>) {
        for event in input
            .iter()
            .filter_map(UnknownEvent::as_event::<ParamValueEvent>)
        {
            self.apply(event);
        }
    }
}

impl Plugin for Echo {
    type Shared<'a> = Controls;
    type MainThread<'a> = Main<'a>;
    type AudioProcessor<'a> = Processor<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<'_, Self>, controls: Option<&Controls>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginParams>()
            .register::<PluginRender>()
            .register::<PluginState>()
            .register::<PluginTail>();
        if controls.is_some_and(|controls| controls.variant == Variant::Gui) {
            builder.register::<clack_extensions::gui::PluginGui>();
        }
        if controls.is_some_and(|controls| controls.variant == Variant::Latency) {
            builder.register::<PluginLatency>();
        }
        if controls
            .is_some_and(|controls| matches!(controls.variant, Variant::Plain | Variant::Folder))
        {
            builder.register::<PluginPresetLoad>();
        }
    }
}
impl PluginShared<'_> for Controls {}
impl<'a> PluginMainThread<'a, Controls> for Main<'a> {}

impl PluginPresetLoadImpl for Main<'_> {
    fn load_from_location(
        &self,
        location: Location<'_>,
        key: Option<&CStr>,
    ) -> Result<(), PluginError> {
        presets::load(
            self.2,
            location,
            key,
            if self.0.variant == Variant::Folder {
                &[]
            } else {
                presets::ECHO
            },
            PARAMS[0].2,
            |feedback| {
                self.0.values[0].store(feedback.to_bits(), Ordering::Release);
            },
        )
    }
}

impl PluginRenderImpl for Main<'_> {
    fn has_hard_realtime_requirement(&self) -> bool {
        false
    }

    fn set(&self, mode: RenderMode) -> Result<(), PluginError> {
        self.1.set(mode);
        Ok(())
    }
}

fixture_gui!(Main<'_>, FAILURE, |_: &Main<'_>, step: Call| {
    call(step).then_some(()).ok_or(FAILURE)
});

impl PluginAudioPortsImpl for Main<'_> {
    fn count(&self, _: bool) -> u32 {
        1 + u32::from(self.0.variant == Variant::Latency)
    }
    fn get(&self, index: u32, input: bool, writer: &mut AudioPortInfoWriter<'_>) {
        let main = index == 0;
        let mono = !main || (self.0.variant == Variant::Mono && input);
        writer.set(&AudioPortInfo {
            id: ClapId::new(index),
            name: if main { b"Main" } else { b"Aux" },
            flags: if main {
                AudioPortFlags::IS_MAIN
            } else {
                AudioPortFlags::empty()
            },
            channel_count: if mono { 1 } else { 2 },
            port_type: Some(if mono {
                AudioPortType::MONO
            } else {
                AudioPortType::STEREO
            }),
            in_place_pair: None,
        });
    }
}
impl PluginLatencyImpl for Main<'_> {
    fn get(&self) -> u32 {
        u32::try_from(LATENCY).expect("fixture latency fits in u32")
    }
}
impl PluginTailImpl for Processor<'_> {
    fn get(&self) -> TailLength {
        // Even at maximum Feedback, 128 repeats decay below -90 dBFS.
        let frames = self
            .delay
            .len()
            .saturating_mul(128)
            .saturating_add(usize::from(self.controls.variant == Variant::Latency) * LATENCY);
        TailLength::from_raw(u32::try_from(frames).unwrap_or(u32::MAX))
    }
}
impl PluginStateImpl for Main<'_> {
    fn save(&self, output: &mut OutputStream<'_>) -> Result<(), PluginError> {
        for value in &self.0.values {
            output
                .write_all(&value.load(Ordering::Acquire).to_le_bytes())
                .map_err(|_stream| FAILURE)?;
        }
        Ok(())
    }
    fn load(&self, input: &mut InputStream<'_>) -> Result<(), PluginError> {
        let mut bytes = [0; 16];
        input.read_exact(&mut bytes).map_err(|_stream| FAILURE)?;
        let values = bytes.as_chunks::<8>().0;
        for (bytes, (_, _, max)) in values.iter().zip(PARAMS) {
            if !(0.0..=max).contains(&f64::from_le_bytes(*bytes)) {
                return Err(FAILURE);
            }
        }
        for (bytes, value) in values.iter().zip(&self.0.values) {
            value.store(u64::from_le_bytes(*bytes), Ordering::Release);
        }
        // Fail after applying the bytes so the host has to roll back the load.
        if FIXTURE_FAIL_LOAD
            .compare_exchange(1, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            return Err(FAILURE);
        }
        Ok(())
    }
}
impl PluginMainThreadParams for Main<'_> {
    fn count(&self) -> u32 {
        2
    }
    fn get_info(&self, index: u32, writer: &mut ParamInfoWriter<'_>) {
        if let Some(&(id, name, max_value)) = PARAMS.get(index as usize) {
            writer.set(&ParamInfo {
                id,
                name,
                max_value,
                min_value: 0.0,
                default_value: 0.5,
                flags: ParamInfoFlags::IS_AUTOMATABLE,
                cookie: Cookie::empty(),
                module: b"",
            });
        }
    }
    fn get_value(&self, id: ClapId) -> Option<f64> {
        let index = PARAMS.iter().position(|(param, _, _)| *param == id)?;
        Some(f64::from_bits(self.0.values[index].load(Ordering::Acquire)))
    }
    fn value_to_text(
        &self,
        _: ClapId,
        value: f64,
        writer: &mut ParamDisplayWriter<'_>,
    ) -> fmt::Result {
        write!(writer, "{value:.2}")
    }
    fn text_to_value(&self, _: ClapId, text: &CStr) -> Option<f64> {
        text.to_str().ok()?.parse().ok()
    }
    fn flush(&self, input: &InputEvents<'_>, _: &mut OutputEvents<'_>) {
        self.0.flush(input);
    }
}
impl PluginAudioProcessorParams for Processor<'_> {
    fn flush(&mut self, input: &InputEvents<'_>, _: &mut OutputEvents<'_>) {
        self.controls.flush(input);
    }
}
impl<'a> PluginAudioProcessor<'a, Controls, Main<'a>> for Processor<'a> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the fixture uses whole sample frames at positive rates"
    )]
    fn activate(
        host: HostAudioProcessorHandle<'a>,
        main: &Main<'a>,
        controls: &'a Controls,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(Self {
            controls,
            host: host.shared(),
            offline: main.1.get() == RenderMode::Offline,
            delay: vec![[0.0; 2]; ((config.sample_rate / 10.0) as usize).max(1)],
            latency: [[0.0; 2]; LATENCY],
            frame: 0,
            fed: false,
        })
    }

    fn stop_processing(&mut self) {
        if !self.offline {
            FIXTURE_STOPS.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the echo processes f32 samples"
    )]
    fn process(
        &mut self,
        time: Process<'_>,
        mut audio: Audio<'_>,
        events: Events<'_>,
    ) -> Result<ProcessStatus, PluginError> {
        let check = self
            .host
            .get_extension::<HostThreadCheck>()
            .ok_or(FAILURE)?;
        if check.is_main_thread(&self.host) != Some(self.offline)
            || check.is_audio_thread(&self.host) != Some(true)
        {
            return Err(FAILURE);
        }
        time.transport.ok_or(FAILURE)?;
        let edit = EDIT.swap(u64::MAX, Ordering::AcqRel);
        if edit != u64::MAX {
            self.controls.values[0].store(edit, Ordering::Release);
            let _reported = events.output.try_push(ParamValueEvent::new(
                0,
                PARAMS[0].0,
                Pckn::match_all(),
                f64::from_bits(edit),
            ));
        }
        if self.controls.variant == Variant::Latency {
            // An unconnected mono port still needs its declared channel buffer.
            let mut aux = audio.port_pair(1).ok_or(FAILURE)?;
            let channels = aux
                .channels()
                .map_err(|_layout| FAILURE)?
                .into_f32()
                .ok_or(FAILURE)?;
            let Some(ChannelPair::InputOutput(input, output)) = channels.into_iter().next() else {
                return Err(FAILURE);
            };
            if input.iter().any(|&sample| sample != 0.0) {
                return Err(FAILURE);
            }
            output.fill(1.0);
        }
        let mut port = audio.port_pair(0).ok_or(FAILURE)?;
        let mut channels = port
            .channels()
            .map_err(|_layout| FAILURE)?
            .into_f32()
            .ok_or(FAILURE)?
            .into_iter();
        let (
            Some(ChannelPair::InputOutput(left, out_l)),
            Some(ChannelPair::InputOutput(right, out_r)),
        ) = (channels.next(), channels.next())
        else {
            return Err(FAILURE);
        };
        let mut events = events.input.iter().peekable();
        for (offset, (&left, &right)) in left.iter().zip(right).enumerate() {
            while events
                .peek()
                .is_some_and(|event| event.header().time() as usize == offset)
            {
                let value = events
                    .next()
                    .and_then(UnknownEvent::as_event::<ParamValueEvent>)
                    .ok_or(FAILURE)?;
                self.controls.apply(value);
            }
            let [feedback, mix] = self
                .controls
                .values
                .each_ref()
                .map(|value| f64::from_bits(value.load(Ordering::Acquire)) as f32);
            self.fed |= left != 0.0 || right != 0.0;
            let index = self.frame % self.delay.len();
            let mut out = self.delay[index];
            for (channel, dry) in [left, right].into_iter().enumerate() {
                self.delay[index][channel] = dry + out[channel] * feedback;
                out[channel] = dry * (1.0 - mix) + out[channel] * mix;
            }
            if self.controls.variant == Variant::Latency {
                std::mem::swap(&mut self.latency[self.frame % LATENCY], &mut out);
            }
            [out_l[offset], out_r[offset]] = out;
            self.frame += 1;
        }
        Ok(if self.controls.variant == Variant::Endless {
            ProcessStatus::Continue
        } else if self.fed {
            ProcessStatus::Tail
        } else {
            ProcessStatus::Sleep
        })
    }
}
