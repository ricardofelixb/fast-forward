//! Device output and a real-time clock for sessions without a device.

use std::{
    env, fmt, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ff_core::{OUTPUT_BUFFER_FRAMES, Project, write_atomic};
use ff_dsp::{EqSpectrumTap, MeterBank};
use serde::{Deserialize, Serialize};

use crate::live::{EngineInput, LiveEngine};

#[cfg(test)]
mod tests;

/// Configuration for a live session's output.
#[derive(Clone, Copy, Debug)]
pub struct AudioOptions {
    /// Skip all device discovery and use the silent clock.
    pub no_audio: bool,
    /// Preferred callback size in frames (32 to 2048).
    pub buffer: u32,
}

impl Default for AudioOptions {
    fn default() -> Self {
        Self {
            no_audio: false,
            buffer: 256,
        }
    }
}

impl AudioOptions {
    /// Uses an explicit launch override, the machine preference, or the built-in default.
    pub fn from_preference(buffer: Option<u32>, no_audio: bool) -> Self {
        Self {
            buffer: buffer
                .or_else(|| buffer_path().as_deref().and_then(read_buffer))
                .unwrap_or_else(|| Self::default().buffer),
            no_audio,
        }
    }
}

fn buffer_path() -> Option<PathBuf> {
    user_config_file("output-buffer")
}

pub(crate) fn user_config_file(name: &str) -> Option<PathBuf> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let config =
        absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|p| p.join(".config")))?;
    Some(config.join("fast-forward").join(name))
}

fn read_buffer(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|frames| OUTPUT_BUFFER_FRAMES.contains(frames))
}

fn write_buffer(path: &Path, frames: u32) -> Result<()> {
    let folder = path.parent().context("no settings folder")?;
    fs::create_dir_all(folder).context("could not create the settings folder")?;
    write_atomic(path, true, |file| writeln!(file, "{frames}"))
        .context("could not save the output buffer preference")
}

/// The running output device and its callback error count.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct AudioStatus {
    /// Host API used by the stream.
    pub host: String,
    /// Default output device as described by that host.
    pub device: String,
    /// Stream sample rate in Hz.
    pub rate: u32,
    /// Current buffer size in frames, measured from output callbacks.
    pub buffer: Option<u32>,
    /// Errors reported to the stream callback.
    pub errors: u64,
}

/// Owns the stream or clock for as long as the session is running.
pub struct AudioOutput(Output);

impl fmt::Debug for AudioOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioOutput")
            .field("audio", &self.status())
            .field("reason", &self.reason())
            .finish_non_exhaustive()
    }
}

enum Output {
    Device(DeviceOutput),
    Simulated(SimulatedOutput),
    Silent {
        _clock: SilentClock,
        reason: &'static str,
    },
}

/// A frame-driven output for in-process tests. It never opens a device or starts a clock thread.
#[derive(Clone)]
pub struct SimulatedOutput {
    engine: Arc<Mutex<LiveEngine>>,
    clock: Arc<dyn Fn() -> Instant + Send + Sync>,
}

impl fmt::Debug for SimulatedOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimulatedOutput").finish_non_exhaustive()
    }
}

impl SimulatedOutput {
    /// Advances the attached engine by one stereo block with the injected callback clock.
    ///
    /// # Panics
    /// Panics if a previous simulated callback panicked while holding the engine lock.
    pub fn process(&self, out: &mut [f32]) {
        self.engine
            .lock()
            .expect("simulated output lock")
            .process_at(out, (self.clock)());
    }
}

impl AudioOutput {
    pub(crate) fn simulated(
        engine: LiveEngine,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> (Self, SimulatedOutput) {
        let output = SimulatedOutput {
            engine: Arc::new(Mutex::new(engine)),
            clock: Arc::new(clock),
        };
        (Self(Output::Simulated(output.clone())), output)
    }

    pub(crate) fn now(&self) -> Instant {
        if let Output::Simulated(output) = &self.0 {
            (output.clock)()
        } else {
            Instant::now()
        }
    }

    pub(crate) fn flush_simulated_controls(&self) {
        if let Output::Simulated(output) = &self.0 {
            output.process(&mut []);
        }
    }

    /// Opens a stereo output, trying the default host first and a silent clock last.
    ///
    /// # Errors
    /// Returns an error for an invalid buffer size or if the silent thread cannot start.
    pub fn open(project: &Project, options: AudioOptions) -> Result<(Self, EngineInput)> {
        Self::open_with_audio(project, options, Arc::default(), Arc::default(), None)
    }

    pub(crate) fn open_with_audio(
        project: &Project,
        options: AudioOptions,
        meters: Arc<MeterBank>,
        eq_tap: Arc<EqSpectrumTap>,
        path: Option<&Path>,
    ) -> Result<(Self, EngineInput)> {
        validate_buffer(options.buffer)?;
        let reason = if options.no_audio {
            "disabled by --no-audio"
        } else {
            let default = cpal::default_host();
            let preferred = default.id();
            if let Some(opened) =
                open_host(&default, project, options.buffer, &meters, &eq_tap, path)
            {
                return Ok(opened);
            }
            for id in cpal::available_hosts()
                .into_iter()
                .filter(|id| *id != preferred)
            {
                if let Ok(host) = cpal::host_from_id(id)
                    && let Some(opened) =
                        open_host(&host, project, options.buffer, &meters, &eq_tap, path)
                {
                    return Ok(opened);
                }
            }
            "no default stereo output could be opened"
        };
        let (engine, input) =
            LiveEngine::new_with_plugins(project, ff_dsp::SAMPLE_RATE, meters, path, false);
        let engine = engine.with_eq_tap(eq_tap);
        Ok((Self::silent(engine, options.buffer, reason)?, input))
    }

    pub(crate) fn silent(engine: LiveEngine, buffer: u32, reason: &'static str) -> Result<Self> {
        Ok(Self(Output::Silent {
            _clock: SilentClock::start(engine, buffer)?,
            reason,
        }))
    }

    /// Reads device metadata without running code in the audio callback.
    pub fn status(&self) -> Option<AudioStatus> {
        match &self.0 {
            Output::Device(device) => Some(device.status()),
            Output::Silent { .. } | Output::Simulated(_) => None,
        }
    }

    /// Explains why a session has no output, if it runs silently.
    pub fn reason(&self) -> Option<&'static str> {
        match &self.0 {
            Output::Silent { reason, .. } => Some(reason),
            Output::Simulated(_) => Some("simulated output"),
            Output::Device(_) => None,
        }
    }

    pub(crate) fn reopen(&mut self, buffer: u32) -> Result<AudioStatus> {
        validate_buffer(buffer)?;
        let Output::Device(device) = &mut self.0 else {
            anyhow::bail!("no audio output stream is open");
        };
        device.reopen(buffer, || {
            let path =
                buffer_path().context("set XDG_CONFIG_HOME or HOME to save the output buffer")?;
            write_buffer(&path, buffer)
        })?;
        Ok(device.status())
    }
}

fn validate_buffer(buffer: u32) -> Result<()> {
    ensure!(
        OUTPUT_BUFFER_FRAMES.contains(&buffer),
        "buffer size must be between 32 and 2048 frames"
    );
    Ok(())
}

fn open_host(
    host: &cpal::Host,
    project: &Project,
    buffer: u32,
    meters: &Arc<MeterBank>,
    eq_tap: &Arc<EqSpectrumTap>,
    path: Option<&Path>,
) -> Option<(AudioOutput, EngineInput)> {
    let device = host.default_output_device()?;
    let rate = device.default_output_config().ok()?.sample_rate();
    let info = AudioStatus {
        host: host.id().name().into(),
        device: device.description().ok()?.name().to_owned(),
        rate,
        buffer: None,
        errors: 0,
    };
    let (engine, mut input) = LiveEngine::new_with_audio(project, rate, Arc::clone(meters), path);
    let engine = engine
        .with_eq_tap(Arc::clone(eq_tap))
        .with_history(&mut input);
    let output = DeviceOutput::start(info, engine, buffer, move |buffer_size, mut callback| {
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: rate,
            buffer_size,
        };
        let state = Arc::clone(&callback.state);
        let stream = device.build_output_stream(
            config,
            move |out, _| callback.process(out),
            move |error| state.error(error.kind()),
            None,
        )?;
        stream.play()?;
        Ok(Box::new(stream))
    })
    .ok()?;
    Some((AudioOutput(Output::Device(output)), input))
}

type OpenStream = dyn Fn(cpal::BufferSize, OutputCallback) -> Result<Box<dyn Send>> + Send;
type EngineSlot = Arc<Mutex<Option<Box<LiveEngine>>>>;

struct DeviceOutput {
    running: RunningStream,
    info: AudioStatus,
    open: Box<OpenStream>,
    engine: EngineSlot,
}

impl DeviceOutput {
    fn start(
        info: AudioStatus,
        engine: LiveEngine,
        buffer: u32,
        open: impl Fn(cpal::BufferSize, OutputCallback) -> Result<Box<dyn Send>> + Send + 'static,
    ) -> Result<Self> {
        let engine = Arc::new(Mutex::new(Some(Box::new(engine))));
        // At launch, audio on the host default is better than no audio at all.
        let launch = |size| RunningStream::open(&open, &engine, size, false);
        let running = launch(cpal::BufferSize::Fixed(buffer))
            .or_else(|_| launch(cpal::BufferSize::Default))?;
        running.state.active.store(true, Ordering::Release);
        Ok(Self {
            running,
            info,
            open: Box::new(open),
            engine,
        })
    }

    fn reopen(&mut self, buffer: u32, save: impl FnOnce() -> Result<()>) -> Result<()> {
        // On a live change the old stream is the fallback. Do not replace it with Default.
        let next = RunningStream::open(
            &*self.open,
            &self.engine,
            cpal::BufferSize::Fixed(buffer),
            true,
        )?;
        next.wait_until_ready()?;
        save()?;
        drop(std::mem::replace(&mut self.running, next));
        self.running.state.active.store(true, Ordering::Release);
        // While both streams were open, PipeWire could still be using the old quantum.
        // The change is committed; without a fresh callback the size remains unknown.
        wait_for_callback(|| self.running.state.buffer().is_some());
        Ok(())
    }

    fn status(&self) -> AudioStatus {
        AudioStatus {
            buffer: self.running.state.buffer(),
            errors: self.running.state.errors.load(Ordering::Relaxed),
            ..self.info.clone()
        }
    }
}

struct RunningStream {
    _stream: Box<dyn Send>,
    state: Arc<CallbackState>,
}

#[derive(Default)]
struct CallbackState {
    active: AtomicBool,
    failed: AtomicBool,
    ready: AtomicBool,
    frames: AtomicU32,
    errors: AtomicU64,
}

impl CallbackState {
    fn error(&self, kind: cpal::ErrorKind) {
        self.errors.fetch_add(1, Ordering::Relaxed);
        if matches!(
            kind,
            cpal::ErrorKind::DeviceNotAvailable
                | cpal::ErrorKind::StreamInvalidated
                | cpal::ErrorKind::HostUnavailable
        ) {
            self.failed.store(true, Ordering::Release);
        }
    }

    fn buffer(&self) -> Option<u32> {
        let frames = self.frames.load(Ordering::Relaxed);
        (frames > 0).then_some(frames)
    }
}

impl RunningStream {
    fn open(
        open: &OpenStream,
        slot: &EngineSlot,
        size: cpal::BufferSize,
        reset_history: bool,
    ) -> Result<Self> {
        let state = Arc::new(CallbackState::default());
        let stream = open(
            size,
            OutputCallback {
                engine: None,
                slot: Arc::clone(slot),
                state: Arc::clone(&state),
                reset_history,
            },
        )?;
        Ok(Self {
            _stream: stream,
            state,
        })
    }

    fn wait_until_ready(&self) -> Result<()> {
        let failed = || self.state.errors.load(Ordering::Relaxed) > 0;
        wait_for_callback(|| failed() || self.state.ready.load(Ordering::Relaxed));
        ensure!(
            !failed(),
            "the device reported an error starting the new output stream"
        );
        ensure!(
            self.state.ready.load(Ordering::Relaxed),
            "the new output stream did not start"
        );
        Ok(())
    }
}

impl Drop for RunningStream {
    fn drop(&mut self) {
        // Stop handing work to the callback before the backend joins it. Its
        // Drop returns the stopped engine; neither the error nor audio callback disposes it.
        self.state.active.store(false, Ordering::Release);
    }
}

fn wait_for_callback(ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(1);
    while !ready() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(2));
    }
}

struct OutputCallback {
    engine: Option<Box<LiveEngine>>,
    slot: EngineSlot,
    state: Arc<CallbackState>,
    reset_history: bool,
}

impl OutputCallback {
    fn process(&mut self, out: &mut [f32]) {
        let at = Instant::now();
        if self.state.failed.load(Ordering::Acquire) {
            out.fill(0.0);
            return;
        }
        if !self.state.active.load(Ordering::Acquire) {
            out.fill(0.0);
            if out.len() >= 2 {
                self.state.ready.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.engine.is_none()
            && let Ok(mut slot) = self.slot.try_lock()
        {
            self.engine = slot.take();
        }
        if let Some(engine) = &mut self.engine {
            if std::mem::take(&mut self.reset_history) {
                engine.reset_history();
            }
            engine.process_at(out, at);
            // PipeWire treats Fixed as node.latency, not a guarantee. Measure only
            // callbacks carrying the engine, not those from the staged stream.
            if let Ok(frames @ 1..) = u32::try_from(out.len() / 2) {
                self.state.frames.store(frames, Ordering::Relaxed);
            }
        } else {
            out.fill(0.0);
        }
    }
}

impl Drop for OutputCallback {
    fn drop(&mut self) {
        // The retired stream gives up the same engine, including transport and input state.
        // Steady-state audio never takes this lock and a starting callback never blocks on it.
        if let Some(mut engine) = self.engine.take() {
            engine.stop_hosted();
            *self.slot.lock().expect("engine slot holds no user code") = Some(engine);
        }
    }
}

#[derive(Debug)]
struct SilentClock {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SilentClock {
    fn start(mut engine: LiveEngine, buffer: u32) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let mut scratch = vec![0.0; buffer as usize * 2];
        let period = Duration::from_secs_f64(f64::from(buffer) / f64::from(ff_dsp::SAMPLE_RATE));
        let thread = thread::Builder::new()
            .name("ff-silent".into())
            .spawn(move || {
                let mut next = Instant::now();
                while !stopped.load(Ordering::Acquire) {
                    let now = Instant::now();
                    if now < next {
                        thread::park_timeout(next - now);
                    } else {
                        engine.process_at(&mut scratch, now);
                        next += period;
                        // Avoid a burst of callbacks after the machine sleeps.
                        if now > next + period {
                            next = now + period;
                        }
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for SilentClock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            drop(thread.join());
        }
    }
}
