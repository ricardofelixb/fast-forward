//! Device output and a real-time clock for sessions without a device.

use std::{
    fmt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ff_core::{OUTPUT_BUFFER_FRAMES, Project};
use ff_dsp::MeterBank;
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

/// The running output device and its callback error count.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct AudioStatus {
    /// Host API used by the stream.
    pub host: String,
    /// Default output device as described by that host.
    pub device: String,
    /// Stream sample rate in Hz.
    pub rate: u32,
    /// Current buffer size in frames, when the host reports it.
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
    Device {
        stream: cpal::Stream,
        info: AudioStatus,
        errors: Arc<AtomicU64>,
    },
    Silent {
        _clock: SilentClock,
        reason: &'static str,
    },
}

impl AudioOutput {
    /// Opens a stereo output, trying the default host first and a silent clock last.
    ///
    /// # Errors
    /// Returns an error for an invalid buffer size or if the silent thread cannot start.
    pub fn open(project: &Project, options: AudioOptions) -> Result<(Self, EngineInput)> {
        Self::open_with_audio(project, options, Arc::default(), None)
    }

    pub(crate) fn open_with_audio(
        project: &Project,
        options: AudioOptions,
        meters: Arc<MeterBank>,
        path: Option<&Path>,
    ) -> Result<(Self, EngineInput)> {
        ensure!(
            OUTPUT_BUFFER_FRAMES.contains(&options.buffer),
            "buffer size must be between 32 and 2048 frames"
        );
        let reason = if options.no_audio {
            "disabled by --no-audio"
        } else {
            let default = cpal::default_host();
            let preferred = default.id();
            if let Some(opened) = open_host(&default, project, options.buffer, &meters, path) {
                return Ok(opened);
            }
            for id in cpal::available_hosts()
                .into_iter()
                .filter(|id| *id != preferred)
            {
                if let Ok(host) = cpal::host_from_id(id)
                    && let Some(opened) = open_host(&host, project, options.buffer, &meters, path)
                {
                    return Ok(opened);
                }
            }
            "no default stereo output could be opened"
        };
        let (engine, input) =
            LiveEngine::new_with_audio(project, ff_dsp::SAMPLE_RATE, meters, path);
        let clock = SilentClock::start(engine, options.buffer)?;
        Ok((
            Self(Output::Silent {
                _clock: clock,
                reason,
            }),
            input,
        ))
    }

    /// Reads device metadata without running code in the audio callback.
    pub fn status(&self) -> Option<AudioStatus> {
        let Output::Device {
            stream,
            info,
            errors,
        } = &self.0
        else {
            return None;
        };
        Some(AudioStatus {
            buffer: stream.buffer_size().ok(),
            errors: errors.load(Ordering::Relaxed),
            ..info.clone()
        })
    }

    /// Explains why a session has no output, if it runs silently.
    pub fn reason(&self) -> Option<&'static str> {
        match &self.0 {
            Output::Silent { reason, .. } => Some(reason),
            Output::Device { .. } => None,
        }
    }
}

fn open_host(
    host: &cpal::Host,
    project: &Project,
    buffer: u32,
    meters: &Arc<MeterBank>,
    path: Option<&Path>,
) -> Option<(AudioOutput, EngineInput)> {
    let device = host.default_output_device()?;
    let rate = device.default_output_config().ok()?.sample_rate();
    let name = device.description().ok()?.name().to_owned();
    for buffer_size in [cpal::BufferSize::Fixed(buffer), cpal::BufferSize::Default] {
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: rate,
            buffer_size,
        };
        let (mut engine, input) =
            LiveEngine::new_with_audio(project, rate, Arc::clone(meters), path);
        let errors = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&errors);
        if let Ok(stream) = device.build_output_stream(
            config,
            move |out: &mut [f32], _| engine.process(out),
            move |_| {
                count.fetch_add(1, Ordering::Relaxed);
            },
            None,
        ) && stream.play().is_ok()
        {
            let info = AudioStatus {
                host: host.id().name().into(),
                device: name,
                rate,
                buffer: None,
                errors: 0,
            };
            return Some((
                AudioOutput(Output::Device {
                    stream,
                    info,
                    errors,
                }),
                input,
            ));
        }
    }
    None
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
                        engine.process(&mut scratch);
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
