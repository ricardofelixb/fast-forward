//! Exercise the CLAP host through Clack's in-process factory and process ABI.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::sync::Mutex;
use std::thread::{self, ThreadId};

use clack_extensions::audio_ports::*;
use clack_extensions::note_ports::*;
use clack_extensions::thread_check::HostThreadCheck;
use clack_plugin::events::event_types::{MidiEvent, NoteOffEvent, NoteOnEvent};
use clack_plugin::prelude::*;
use ff_clap::{ClapError as Error, Entry, Note};

const ID: &std::ffi::CStr = c"ff.gated-tone";
const NOTE: Note = Note {
    key: 60,
    velocity: 64,
    on: 2,
    off: 6,
};
const RATE: f64 = 44_100.0;
const FRAMES: u32 = 9;
const FAILURE: PluginError = PluginError::Message("fixture failure");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Clap,
    Midi,
    Mono,
    Init,
    Activate,
    Start,
    Process,
}
thread_local! { static MODE: Cell<Mode> = const { Cell::new(Mode::Clap) }; }
type Call = (&'static str, ThreadId, Option<bool>, Option<bool>);
static LOG: Mutex<Vec<Call>> = Mutex::new(Vec::new());

struct Tone<'a> {
    host: HostSharedHandle<'a>,
    mode: Mode,
}
impl<'a> PluginShared<'a> for Tone<'a> {}
impl Tone<'_> {
    fn record(&self, step: &'static str) {
        let check = self.host.get_extension::<HostThreadCheck>();
        LOG.lock()
            .expect("probe lock is not held across plugin calls")
            .push((
                step,
                thread::current().id(),
                check.and_then(|c| c.is_main_thread(&self.host)),
                check.and_then(|c| c.is_audio_thread(&self.host)),
            ));
    }
}
impl Drop for Tone<'_> {
    fn drop(&mut self) {
        self.record("destroy");
    }
}

struct Fixture;
struct Main<'a>(&'a Tone<'a>);
struct AudioThread<'a>(&'a Tone<'a>);
impl Plugin for Fixture {
    type Shared<'a> = Tone<'a>;
    type MainThread<'a> = Main<'a>;
    type AudioProcessor<'a> = AudioThread<'a>;
    fn declare_extensions(builder: &mut PluginExtensions<'_, Self>, _: Option<&Tone<'_>>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>();
    }
}
impl DefaultPluginFactory for Fixture {
    fn get_descriptor() -> PluginDescriptor {
        PluginDescriptor::new("ff.gated-tone", "Gated tone")
    }
    fn new_shared(host: HostSharedHandle<'_>) -> Result<Tone<'_>, PluginError> {
        Ok(Tone {
            host,
            mode: MODE.get(),
        })
    }
    fn new_main_thread<'a>(
        _: HostMainThreadHandle<'a>,
        tone: &'a Tone<'a>,
    ) -> Result<Main<'a>, PluginError> {
        tone.record("init");
        if tone.mode == Mode::Init {
            return Err(FAILURE);
        }
        Ok(Main(tone))
    }
}
impl<'a> PluginMainThread<'a, Tone<'a>> for Main<'a> {
    fn on_main_thread(&self) {
        self.0.record("callback");
    }
}
impl PluginAudioPortsImpl for Main<'_> {
    fn count(&self, is_input: bool) -> u32 {
        u32::from(!is_input)
    }
    fn get(&self, _: u32, _: bool, writer: &mut AudioPortInfoWriter<'_>) {
        writer.set(&AudioPortInfo {
            id: ClapId::new(4),
            name: b"Main",
            flags: AudioPortFlags::IS_MAIN,
            channel_count: if self.0.mode == Mode::Mono { 1 } else { 2 },
            port_type: None,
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
            id: ClapId::new(7),
            name: b"Keys",
            preferred_dialect: None,
            supported_dialects: if self.0.mode == Mode::Midi {
                NoteDialects::MIDI
            } else {
                NoteDialects::CLAP
            },
        });
    }
}
impl<'a> PluginAudioProcessor<'a, Tone<'a>, Main<'a>> for AudioThread<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        _: &Main<'a>,
        tone: &'a Tone<'a>,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        tone.record("activate");
        if tone.mode == Mode::Activate
            || config.sample_rate.to_bits() != RATE.to_bits()
            || config.min_frames_count != FRAMES
            || config.max_frames_count != FRAMES
        {
            return Err(FAILURE);
        }
        Ok(Self(tone))
    }
    fn start_processing(&mut self) -> Result<(), PluginError> {
        self.0.record("start");
        if self.0.mode == Mode::Start {
            return Err(FAILURE);
        }
        Ok(())
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "CLAP velocity is rendered into f32 samples"
    )]
    fn process(
        &mut self,
        _: Process<'_>,
        mut audio: Audio<'_>,
        events: Events<'_>,
    ) -> Result<ProcessStatus, PluginError> {
        self.0.record("process");
        self.0.host.request_callback();
        self.0.host.request_callback();
        if self.0.mode == Mode::Process {
            return Err(FAILURE);
        }
        let mut port = audio.output_port(0).ok_or(FAILURE)?;
        let mut channels = port
            .channels()
            .map_err(|_buffer_error| FAILURE)?
            .into_f32()
            .ok_or(FAILURE)?;
        for (channel, samples) in channels.iter_mut().enumerate() {
            let mut gain = 0.0;
            let mut pending = events.input.iter().peekable();
            for (frame, sample) in samples.iter_mut().enumerate() {
                while pending
                    .peek()
                    .is_some_and(|event| event.header().time() as usize == frame)
                {
                    let event = pending.next().ok_or(FAILURE)?;
                    gain = if self.0.mode == Mode::Midi {
                        match event.as_event::<MidiEvent>().ok_or(FAILURE)?.data() {
                            [0x90, 60, velocity] => f32::from(velocity) / 127.0,
                            [0x80, 60, _] => 0.0,
                            _ => return Err(FAILURE),
                        }
                    } else if let Some(on) = event.as_event::<NoteOnEvent>() {
                        if on.pckn() != Pckn::new(0u16, 0u16, 60u16, 0u32) {
                            return Err(FAILURE);
                        }
                        on.velocity() as f32
                    } else if event.as_event::<NoteOffEvent>().is_some() {
                        0.0
                    } else {
                        return Err(FAILURE);
                    };
                }
                *sample = if (frame / 2 + channel).is_multiple_of(2) {
                    gain
                } else {
                    -gain
                };
            }
        }
        Ok(ProcessStatus::Continue)
    }
    fn stop_processing(&mut self) {
        self.0.record("stop");
    }
    fn deactivate(self, _: &Main<'a>) {
        self.0.record("deactivate");
    }
}

#[test]
fn renders_a_gated_stereo_block_and_unwinds_on_each_plugin_failure() {
    let entry = Entry::from_clack::<SinglePluginEntry<Fixture>>(c"/ff-test.clap").unwrap();
    let main = thread::current().id();
    let normal = &[
        "init",
        "activate",
        "start",
        "process",
        "stop",
        "callback",
        "deactivate",
        "destroy",
    ][..];
    for (mode, expected_steps) in [
        (Mode::Clap, normal),
        (Mode::Midi, normal),
        (Mode::Mono, &["init", "destroy"]),
        (Mode::Init, &["init", "destroy"]),
        (Mode::Activate, &["init", "activate", "destroy"]),
        (
            Mode::Start,
            &["init", "activate", "start", "deactivate", "destroy"],
        ),
        (Mode::Process, normal),
    ] {
        MODE.set(mode);
        let result = entry
            .instantiate(ID)
            .and_then(|mut instance| instance.render_note(RATE, FRAMES, NOTE));
        match mode {
            Mode::Clap | Mode::Midi => {
                let [left, right] = result.unwrap();
                let gain = 64.0 / 127.0;
                let expected = [0.0, 0.0, -gain, -gain, gain, gain, 0.0, 0.0, 0.0];
                assert_eq!(left, expected);
                assert_eq!(right, expected.map(|sample| -sample));
            }
            Mode::Mono => assert!(matches!(result, Err(Error::AudioLayout))),
            _ => assert!(matches!(result, Err(Error::Instance(_)))),
        }
        let log = std::mem::take(&mut *LOG.lock().unwrap());
        assert_eq!(
            log.iter().map(|row| row.0).collect::<Vec<_>>(),
            expected_steps
        );
        let audio_owner = log.iter().find(|row| row.0 == "start").map(|row| row.1);
        for (step, thread, is_main, is_audio) in log {
            let audio = matches!(step, "start" | "process" | "stop");
            assert_eq!((is_main, is_audio), (Some(!audio), Some(audio)), "{step}");
            if audio {
                assert_eq!(Some(thread), audio_owner, "{step}");
                assert_ne!(thread, main);
            } else {
                assert_eq!(thread, main, "{step}");
            }
        }
    }
}

#[test]
fn reports_invalid_library_and_missing_descriptor() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(matches!(
        Entry::load_trusted(file.path()),
        Err(Error::Entry(_))
    ));
    let entry = Entry::from_clack::<SinglePluginEntry<Fixture>>(c"/ff-test.clap").unwrap();
    assert!(matches!(
        entry.instantiate(c"missing"),
        Err(Error::MissingDescriptor(_))
    ));
}
