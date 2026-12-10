use std::{
    cell::Cell,
    collections::BTreeSet,
    ffi::CStr,
    io::{Read, Write},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use super::{events, presets};
use clack_extensions::{
    audio_ports::{
        AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts,
        PluginAudioPortsImpl,
    },
    note_ports::{
        NoteDialects, NotePortInfo, NotePortInfoWriter, PluginNotePorts, PluginNotePortsImpl,
    },
    preset_discovery::{
        HostPresetLoad, PluginPresetLoad, PluginPresetLoadImpl, preset_data::Location,
    },
    render::{PluginRender, PluginRenderImpl, RenderMode},
    state::{PluginState, PluginStateImpl},
    tail::{PluginTail, PluginTailImpl, TailLength},
    thread_check::HostThreadCheck,
};
use clack_plugin::entry::prelude::{HostInfo, PluginInstance};
use clack_plugin::events::event_types::{
    MidiEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportFlags,
};
use clack_plugin::prelude::*;
use clack_plugin::stream::{InputStream, OutputStream};

mod edit;
mod gui;
pub use edit::{FIXTURE_FAIL_LOAD, FIXTURE_FAIL_SAVE, FIXTURE_LATE_DIRTY, fixture_edit_gain};

fn stall_process() {
    if FIXTURE_STALL_PROCESS.load(Ordering::Relaxed) == 1
        && FIXTURE_STALL_PROCESS
            .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    {
        let deadline = Instant::now() + Duration::from_secs(2);
        while FIXTURE_STALL_PROCESS.load(Ordering::Acquire) == 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

const FAILURE: PluginError = PluginError::Message("gate fixture rejected the host call");
static CREATED: AtomicU32 = AtomicU32::new(0);
static DESTROYED: AtomicU32 = AtomicU32::new(0);

#[doc(hidden)]
pub static FIXTURE_CALLBACKS: AtomicU32 = AtomicU32::new(0);

#[doc(hidden)]
pub static FIXTURE_OFFSETS: AtomicU32 = AtomicU32::new(0);
#[doc(hidden)]
pub static FIXTURE_LIVE_FRAMES: AtomicU32 = AtomicU32::new(0);
#[doc(hidden)]
pub static FIXTURE_LIVE_LOADS: AtomicU32 = AtomicU32::new(0);
#[doc(hidden)]
pub static FIXTURE_DEACTIVATIONS: AtomicU32 = AtomicU32::new(0);
#[doc(hidden)]
pub static FIXTURE_STOPS: AtomicU32 = AtomicU32::new(0);
/// Set to 1 to pause the next live block. The fixture sets it to 2 when
/// paused. Set it to 0 to resume, or let the pause expire after two seconds.
pub static FIXTURE_STALL_PROCESS: AtomicU32 = AtomicU32::new(0);
#[doc(hidden)]
pub static FIXTURE_RESETS: AtomicU32 = AtomicU32::new(0);

/// Counts successful constructions and main-thread destructions of the test synth.
pub fn fixture_instances() -> (u32, u32) {
    (
        CREATED.load(Ordering::Relaxed),
        DESTROYED.load(Ordering::Relaxed),
    )
}

pub(super) fn instance<'a>(
    host: HostInfo<'a>,
    descriptor: &'a PluginDescriptor,
    midi: bool,
) -> PluginInstance<'a> {
    PluginInstance::new::<Gate>(
        host,
        descriptor,
        |host| {
            let shared = Shared {
                host,
                main_thread: thread::current().id(),
                gui: descriptor.id() == Some(c"ff.fixture.gui"),
                id: descriptor.id(),
                read_only: descriptor.id() == Some(c"ff.fixture.read-only"),
                duplicate_names: descriptor.id() == Some(c"ff.fixture.duplicate-names"),
                edit: edit::Controls::new(CREATED.fetch_add(1, Ordering::Relaxed) + 1),
                request_restart: AtomicBool::new(descriptor.id() == Some(c"ff.fixture.events")),
            };
            shared.check(false)?;
            Ok(shared)
        },
        move |host, shared| {
            let events = if descriptor.id() == Some(c"ff.fixture.events") {
                Some(events::Probe::register(host)?)
            } else {
                None
            };
            Ok(Main {
                host,
                shared,
                midi,
                mode: Cell::new(RenderMode::Realtime),
                active: Cell::new(false),
                events,
            })
        },
    )
}

struct Gate;
struct Shared<'a> {
    host: HostSharedHandle<'a>,
    main_thread: thread::ThreadId,
    gui: bool,
    id: Option<&'a CStr>,
    read_only: bool,
    duplicate_names: bool,
    edit: edit::Controls,
    request_restart: AtomicBool,
}
struct Main<'a> {
    host: HostMainThreadHandle<'a>,
    shared: &'a Shared<'a>,
    mode: Cell<RenderMode>,
    active: Cell<bool>,
    midi: bool,
    events: Option<events::Probe>,
}
struct Processor<'a> {
    shared: &'a Shared<'a>,
    rate: f64,
    frame: u64,
    offline: bool,
    active: Vec<(u32, f32)>,
    seen: BTreeSet<u32>,
    release: usize,
    echo: usize,
    echo_status: ProcessStatus,
    finite_tail: bool,
    processing: bool,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "fixture velocity is rendered to f32"
)]
fn note(edge: &UnknownEvent) -> Result<(u32, u16, Option<f32>), PluginError> {
    if let Some(on) = edge.as_event::<NoteOnEvent>() {
        Ok((
            on.note_id().into_specific().ok_or(FAILURE)?,
            on.key().into_specific().ok_or(FAILURE)?,
            Some(on.velocity() as f32),
        ))
    } else if let Some(off) = edge.as_event::<NoteOffEvent>() {
        Ok((
            off.note_id().into_specific().ok_or(FAILURE)?,
            off.key().into_specific().ok_or(FAILURE)?,
            None,
        ))
    } else if let Some(midi) = edge.as_event::<MidiEvent>() {
        let [status, key, velocity] = midi.data();
        Ok((
            u32::from(key),
            u16::from(key),
            (status == 0x90).then(|| f32::from(velocity) / 127.0),
        ))
    } else {
        Err(FAILURE)
    }
}

impl Processor<'_> {
    fn check_audio(&self) -> Result<(), PluginError> {
        self.shared
            .check_roles((!self.offline).then_some(false), true)
    }

    fn check_process(&self) -> Result<(), PluginError> {
        if self.offline && thread::current().id() != self.shared.main_thread {
            return Err(FAILURE);
        }
        self.shared.check_roles(Some(self.offline), true)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "fixture frame positions are small"
    )]
    fn check_transport(&self, time: Process<'_>) -> Result<u64, PluginError> {
        let position = time.transport.ok_or(FAILURE)?;
        let beat = if self.offline {
            self.frame as f64 / self.rate * position.tempo / 60.0
        } else {
            position.song_pos_seconds.to_float() * position.tempo / 60.0
        };
        // Rounding the independent seconds clock can put it just below a bar line.
        let bar = (position.song_pos_beats.to_float() / 4.0).floor();
        let steady = time.steady_time.ok_or(FAILURE)?;
        if ((self.offline || self.frame != 0) && steady != self.frame)
            || !position
                .flags
                .contains(TransportFlags::HAS_TEMPO | TransportFlags::HAS_BEATS_TIMELINE)
            || (position.song_pos_beats.to_float() - beat).abs() > 1e-9
            || (bar > 0.0
                && (!position.flags.contains(TransportFlags::HAS_TIME_SIGNATURE)
                    || position.time_signature_numerator != 4
                    || position.time_signature_denominator != 4
                    || (f64::from(position.bar_number) - bar).abs() > f64::EPSILON
                    || (position.bar_start.to_float() - bar * 4.0).abs() > 1e-9))
        {
            return Err(FAILURE);
        }
        Ok(steady)
    }
}

impl Shared<'_> {
    fn check(&self, audio: bool) -> Result<(), PluginError> {
        self.check_roles(Some(!audio), audio)
    }

    fn check_roles(&self, main: Option<bool>, audio: bool) -> Result<(), PluginError> {
        let check = self
            .host
            .get_extension::<HostThreadCheck>()
            .ok_or(FAILURE)?;
        if main.is_none_or(|main| check.is_main_thread(&self.host) == Some(main))
            && check.is_audio_thread(&self.host) == Some(audio)
        {
            Ok(())
        } else {
            Err(FAILURE)
        }
    }
}
impl PluginPresetLoadImpl for Main<'_> {
    fn load_from_location(
        &self,
        location: Location<'_>,
        key: Option<&CStr>,
    ) -> Result<(), PluginError> {
        let host = self.host.get_extension::<HostPresetLoad>();
        match presets::load_level(location, key) {
            Ok(level) => {
                self.shared.edit.set_level(level);
                if location == Location::Plugin
                    && let Some(host) = host
                {
                    host.loaded(&self.host, location, key);
                }
                Ok(())
            }
            Err(message) => {
                if let Some(host) = host {
                    host.on_error(&self.host, location, key, 0, Some(message));
                }
                Err(FAILURE)
            }
        }
    }
}

impl Drop for Shared<'_> {
    fn drop(&mut self) {
        if self.check(false).is_ok() {
            DESTROYED.fetch_add(1, Ordering::Relaxed);
        }
    }
}
impl Plugin for Gate {
    type Shared<'a> = Shared<'a>;
    type MainThread<'a> = Main<'a>;
    type AudioProcessor<'a> = Processor<'a>;
    fn declare_extensions(builder: &mut PluginExtensions<'_, Self>, shared: Option<&Shared<'_>>) {
        if shared.is_some_and(|shared| shared.gui) {
            builder.register::<clack_extensions::gui::PluginGui>();
        }
        if shared.is_some_and(|shared| shared.id != Some(c"ff.fixture.no-params")) {
            builder.register::<clack_extensions::params::PluginParams>();
        }
        if shared.is_some_and(|shared| shared.id == Some(c"ff.fixture")) {
            builder.register::<PluginPresetLoad>();
        }
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>()
            .register::<PluginRender>()
            .register::<PluginState>()
            .register::<PluginTail>()
            .register::<clack_extensions::timer::PluginTimer>()
            .register::<clack_extensions::posix_fd::PluginPosixFd>();
    }
}
impl<'a> PluginShared<'a> for Shared<'a> {}
impl<'a> PluginMainThread<'a, Shared<'a>> for Main<'a> {
    fn on_main_thread(&self) {
        if self.shared.check(false).is_ok() {
            FIXTURE_CALLBACKS.fetch_add(1, Ordering::Relaxed);
            self.apply_edit();
        }
    }
}
impl clack_extensions::timer::PluginTimerImpl for Main<'_> {
    fn on_timer(&self, id: clack_extensions::timer::TimerId) {
        if let Some(events) = &self.events {
            events.on_timer(self.host, id);
        }
    }
}
impl clack_extensions::posix_fd::PluginPosixFdImpl for Main<'_> {
    fn on_fd(&self, fd: std::os::fd::RawFd, flags: clack_extensions::posix_fd::FdFlags) {
        if let Some(events) = &self.events {
            events.on_fd(self.host, fd, flags, |gain| {
                self.shared.edit.set(gain);
                self.shared.host.request_callback();
            });
        }
    }
}
impl PluginStateImpl for Main<'_> {
    fn save(&self, output: &mut OutputStream<'_>) -> Result<(), PluginError> {
        self.shared.check(false)?;
        self.before_save()?;
        self.send_gui_request()?;
        let gain = self.shared.edit.value();
        output
            .write_all(&[0, 255, 128, gain])
            .and_then(|()| output.write_all(&self.shared.edit.level().to_le_bytes()))
            .map_err(|_stream| FAILURE)?;
        self.after_save();
        Ok(())
    }

    fn load(&self, input: &mut InputStream<'_>) -> Result<(), PluginError> {
        self.shared.check(false)?;
        let mut state = [0; 4];
        input.read_exact(&mut state).map_err(|_stream| FAILURE)?;
        let [0, 255, 128, gain @ 0..=128] = state else {
            return Err(FAILURE);
        };
        let mut level = [0; 8];
        let read = input.read(&mut level).map_err(|_stream| FAILURE)?;
        let level = if read == 0 {
            1.0 // Legacy state ended at Gain.
        } else {
            input
                .read_exact(&mut level[read..])
                .map_err(|_stream| FAILURE)?;
            f64::from_le_bytes(level)
        };
        if !(0.0..=1.0).contains(&level) || input.read(&mut [0]).map_err(|_stream| FAILURE)? != 0 {
            return Err(FAILURE);
        }
        self.shared.edit.set(gain);
        self.shared.edit.set_level(level);
        self.after_load()
    }
}

impl PluginRenderImpl for Main<'_> {
    fn has_hard_realtime_requirement(&self) -> bool {
        false
    }
    fn set(&self, mode: RenderMode) -> Result<(), PluginError> {
        self.shared.check(false)?;
        self.mode.set(mode);
        Ok(())
    }
}
impl PluginAudioPortsImpl for Main<'_> {
    fn count(&self, is_input: bool) -> u32 {
        u32::from(!is_input)
    }
    fn get(&self, _: u32, _: bool, writer: &mut AudioPortInfoWriter<'_>) {
        writer.set(&AudioPortInfo {
            id: ClapId::new(0),
            name: b"Main",
            flags: AudioPortFlags::IS_MAIN,
            channel_count: 2,
            port_type: Some(AudioPortType::STEREO),
            in_place_pair: None,
        });
    }
}
impl PluginNotePortsImpl for Main<'_> {
    fn count(&self, is_input: bool) -> u32 {
        u32::from(is_input)
    }
    fn get(&self, _: u32, _: bool, writer: &mut NotePortInfoWriter<'_>) {
        writer.set(&NotePortInfo {
            id: ClapId::new(0),
            name: b"Keys",
            preferred_dialect: None,
            supported_dialects: if self.midi {
                NoteDialects::MIDI
            } else {
                NoteDialects::CLAP
            },
        });
    }
}
impl PluginTailImpl for Processor<'_> {
    fn get(&self) -> TailLength {
        TailLength::Finite(6003)
    }
}
impl<'a> PluginAudioProcessor<'a, Shared<'a>, Main<'a>> for Processor<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        main: &Main<'a>,
        shared: &'a Shared<'a>,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        shared.check(false)?;
        if config.min_frames_count != 1 || config.max_frames_count != 64 {
            return Err(FAILURE);
        }
        main.active.set(main.mode.get() == RenderMode::Realtime);
        Ok(Self {
            shared,
            rate: config.sample_rate,
            frame: 0,
            offline: main.mode.get() == RenderMode::Offline,
            active: Vec::with_capacity(128),
            seen: BTreeSet::new(),
            release: 0,
            echo: 0,
            echo_status: ProcessStatus::Tail,
            finite_tail: false,
            processing: false,
        })
    }

    fn start_processing(&mut self) -> Result<(), PluginError> {
        self.check_audio()?;
        self.processing = true;
        self.shared.host.request_callback();
        if self.shared.request_restart.swap(false, Ordering::Relaxed) {
            self.shared.host.request_process();
            self.shared.host.request_restart();
        }
        Ok(())
    }

    fn deactivate(self, main: &Main<'a>) {
        main.active.set(false);
        if self.shared.check(false).is_ok() && !self.processing {
            FIXTURE_DEACTIVATIONS.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn stop_processing(&mut self) {
        if self.check_audio().is_ok() {
            self.processing = false;
            FIXTURE_STOPS.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn reset(&mut self) {
        if self.check_audio().is_ok() {
            FIXTURE_RESETS.fetch_add(1, Ordering::Relaxed);
        }
        self.active.clear();
        self.release = 0;
        self.echo = 0;
    }

    fn process(
        &mut self,
        time: Process<'_>,
        mut audio: Audio<'_>,
        events: Events<'_>,
    ) -> Result<ProcessStatus, PluginError> {
        self.check_process()?;
        if !self.offline {
            stall_process();
        }
        if self.shared.edit.has_edit() {
            self.shared.host.request_callback();
        }
        let steady = self.check_transport(time)?;
        let mut port = audio.output_port(0).ok_or(FAILURE)?;
        let mut channels = port
            .channels()
            .map_err(|_layout| FAILURE)?
            .into_f32()
            .ok_or(FAILURE)?;
        let mut channels = channels.iter_mut();
        let left = channels.next().ok_or(FAILURE)?;
        let right = channels.next().ok_or(FAILURE)?;
        let mut gain = self.shared.edit.amplitude();
        let mut pending = events.input.iter().peekable();
        for (offset, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let mut saw_on = false;
            let mut saw_note = false;
            while pending
                .peek()
                .is_some_and(|edge| edge.header().time() as usize == offset)
            {
                let edge = pending.next().ok_or(FAILURE)?;
                if offset != 0 {
                    FIXTURE_OFFSETS.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(value) = edge.as_event::<ParamValueEvent>() {
                    if saw_note {
                        return Err(FAILURE);
                    }
                    self.shared.edit.apply_value(value, self.shared.read_only);
                    gain = self.shared.edit.amplitude();
                    continue;
                }
                saw_note = true;
                let (id, key, velocity) = note(edge)?;
                if let Some(velocity) = velocity {
                    if (self.offline && !self.seen.insert(id))
                        || self.active.iter().any(|&(active, _)| active == id)
                        || key == 127
                    {
                        return Err(FAILURE);
                    }
                    saw_on = true;
                    self.active.push((id, velocity));
                } else {
                    let index = self
                        .active
                        .iter()
                        .position(|&(active, _)| active == id)
                        .filter(|_| !saw_on)
                        .ok_or(FAILURE)?;
                    self.active.remove(index);
                    self.release = 3;
                    if key == 124 {
                        self.finite_tail = true;
                    }
                    if matches!(key, 125 | 126) {
                        self.echo = 6003;
                        self.echo_status = if key == 125 {
                            ProcessStatus::Continue
                        } else {
                            ProcessStatus::Tail
                        };
                    }
                }
            }
            let gate: f32 = self.active.iter().map(|&(_, velocity)| velocity).sum();
            let sample = if gate == 0.0 && (self.release != 0 || (1..=3).contains(&self.echo)) {
                1.0 / 128.0
            } else {
                gate
            };
            self.release = self.release.saturating_sub(1);
            self.echo = self.echo.saturating_sub(1);
            *left = sample * gain;
            *right = sample * gain;
        }
        self.frame = steady + left.len() as u64;
        if !self.offline {
            FIXTURE_LIVE_FRAMES.fetch_add(
                u32::try_from(left.len()).map_err(|_overflow| FAILURE)?,
                Ordering::Relaxed,
            );
        }
        if pending.next().is_some() {
            return Err(FAILURE);
        }
        Ok(if self.echo > 0 {
            self.echo_status
        } else if self.finite_tail {
            ProcessStatus::Tail
        } else {
            ProcessStatus::ContinueIfNotQuiet
        })
    }
}
