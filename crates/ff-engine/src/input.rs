//! Session-owned audio input, separate from playback and project edits.

use std::{
    fmt,
    num::NonZeroU16,
    thread,
    time::{Duration, Instant},
};

use ff_core::{Project, Track, TrackKey};
use serde::{Deserialize, Serialize};

use crate::RequestError;

mod cpal;
mod feed;
mod peaks;

pub(crate) use cpal::cpal_input;
pub use feed::{InputErrors, InputReader, InputRoute, InputRouteState, InputSpan};
pub(crate) use feed::{InputValidity, RecentInput};
pub use peaks::InputSamples;

/// An input with a concrete, host-qualified identifier.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct InputDevice {
    /// ID accepted by `input select`.
    pub id: String,
    /// Display label; it need not be unique.
    pub name: String,
}

/// Sample format of the opened input stream.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFormat {
    /// Floating point, with unity magnitude at full scale.
    F32,
    /// Signed 16-bit PCM.
    I16,
    /// Unsigned 16-bit PCM, centered at 32768.
    U16,
}

impl fmt::Display for InputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::F32 => "f32",
            Self::I16 => "i16",
            Self::U16 => "u16",
        })
    }
}

/// Configuration of an opened input stream.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct InputConfig {
    /// Number of interleaved channels.
    pub channels: u16,
    /// Input sample rate, independent of the output clock.
    pub sample_rate_hz: u32,
    /// Native capture sample format.
    pub format: InputFormat,
}

/// Lifecycle of the session's selection.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputState {
    /// No selection.
    #[default]
    Off,
    /// The selected stream is running, possibly silent.
    Active,
    /// The running stream lost its route and was closed.
    Lost,
    /// Opening or running the selected stream failed.
    Error,
}

impl fmt::Display for InputState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Active => "active",
            Self::Lost => "lost",
            Self::Error => "error",
        })
    }
}

/// Why input is unavailable, or a notification from the backend.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum InputFailure {
    /// The session was started without audio.
    #[error("Audio input is disabled.")]
    Disabled,
    /// An input host could not be enumerated.
    #[error("Could not enumerate audio inputs.")]
    Inventory,
    /// No concrete input matches the requested ID.
    #[error("Pinned input device not found.")]
    NotFound,
    /// More than one input reports the requested ID.
    #[error("More than one input has this device ID.")]
    Ambiguous,
    /// The OS denied access to the input.
    #[error("Permission to use the input was denied.")]
    PermissionDenied,
    /// A valid input configuration was unavailable.
    #[error("Could not configure the input stream.")]
    Config,
    /// The input's native format is not handled.
    #[error("The input sample format is unsupported.")]
    UnsupportedFormat,
    /// Building the input stream failed.
    #[error("Could not build the input stream.")]
    Build,
    /// Starting the input stream failed.
    #[error("Could not start the input stream.")]
    Play,
    /// Starting the stream did not deliver a complete frame before the deadline.
    #[error("The input stream did not deliver samples within 500 ms.")]
    StartTimeout,
    /// The original route cannot be guaranteed.
    #[error("The input route changed.")]
    DeviceChanged,
    /// The device or host disappeared.
    #[error("The input device disconnected.")]
    Disconnected,
    /// The backend invalidated the stream.
    #[error("The input stream was invalidated.")]
    Invalidated,
    /// An unexpected capture error stopped the stream.
    #[error("The input stream failed.")]
    Stream,
    /// Samples were missed, but the stream's route is unchanged.
    #[error("The input stream missed samples.")]
    Xrun,
}

impl InputFailure {
    fn request_error(self) -> RequestError {
        let code = match self {
            Self::Disabled => "input_disabled",
            Self::Inventory => "input_inventory",
            Self::NotFound => "input_not_found",
            Self::Ambiguous => "input_ambiguous",
            Self::PermissionDenied => "input_permission_denied",
            Self::Config => "input_config",
            Self::UnsupportedFormat => "input_unsupported_format",
            Self::Build => "input_build",
            Self::Play => "input_play",
            Self::StartTimeout => "input_start_timeout",
            Self::DeviceChanged => "input_device_changed",
            Self::Disconnected => "input_disconnected",
            Self::Invalidated => "input_invalidated",
            Self::Stream => "input_stream",
            Self::Xrun => "input_xrun",
        };
        let hint = match self {
            Self::Disabled => "Start fast-forward serve without --no-audio.",
            Self::PermissionDenied => "Grant microphone access, then select the input again.",
            Self::Inventory => "Check the audio host, then retry fast-forward input list.",
            _ => {
                "Use fast-forward input list for concrete input IDs, then select an input explicitly."
            }
        };
        RequestError::new(code, self.to_string(), hint)
    }

    const fn state(self) -> InputState {
        match self {
            Self::DeviceChanged | Self::Disconnected | Self::Invalidated => InputState::Lost,
            _ => InputState::Error,
        }
    }
}

/// Whether a track's assignment resolves against the current input stream.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackInputState {
    /// The track has no assigned channel.
    Off,
    /// The assigned channel exists on the active stream.
    Active,
    /// The assigned channel cannot be used with the current input.
    Unavailable,
}

impl fmt::Display for TrackInputState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Active => "active",
            Self::Unavailable => "unavailable",
        })
    }
}

/// A project track's current route and input level, before any mixer or transport controls.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TrackInputStatus {
    /// Track ID in the current arrangement order.
    pub track: String,
    /// The project's 1-based channel, even when the input cannot provide it.
    pub channel: Option<NonZeroU16>,
    /// Whether this channel can currently be used.
    pub state: TrackInputState,
    /// Latest channel peak in dBFS, or none when silent or unavailable.
    pub peak_dbfs: Option<f32>,
}

impl TrackInputStatus {
    fn resolve(track: &Track, active_peaks: &[Option<f32>]) -> Self {
        let channel = track.input_channel();
        let (state, peak_dbfs) = match channel {
            None => (TrackInputState::Off, None),
            Some(channel) => match active_peaks.get(usize::from(channel.get()) - 1) {
                Some(&peak) => (TrackInputState::Active, peak),
                None => (TrackInputState::Unavailable, None),
            },
        };
        Self {
            track: track.id().to_owned(),
            channel,
            state,
            peak_dbfs,
        }
    }
}

/// Capture status joined to the current project, separate from output meters.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct InputStatus {
    /// Requested device ID, retained even when unavailable.
    pub selected: Option<String>,
    /// Whether the selection is usable.
    pub state: InputState,
    /// Why input is disabled, lost, or in error.
    pub reason: Option<InputFailure>,
    /// Last successful configuration for this selection.
    pub config: Option<InputConfig>,
    /// Latest peak per channel in dBFS, starting at channel 1; null when no level is available.
    pub peaks_dbfs: Vec<Option<f32>>,
    /// Current track assignments in project order.
    #[serde(default)]
    pub tracks: Vec<TrackInputStatus>,
    /// Session-local capture generation, advanced on each continuity reset.
    #[serde(default)]
    pub generation: u64,
    /// Total known frames discarded because the mono queue was full.
    #[serde(default)]
    pub dropped_frames: u64,
    /// Total backend xruns with an unknown number of missing frames.
    #[serde(default)]
    pub xruns: u64,
}

/// Device I/O used by the owner thread. Construction must not probe or open a device.
pub trait InputBackend: Send {
    /// Enumerates concrete inputs without opening streams. The session hides duplicate IDs.
    ///
    /// # Errors
    /// Returns an inventory failure if inputs could not be enumerated.
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure>;

    /// Resolves and starts exactly the supplied device, without fallback. Reject ambiguous IDs.
    ///
    /// # Errors
    /// Returns the failure to resolve, configure, build, or start the stream.
    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure>;
}

/// A running stream and its private callback publication buffers.
pub struct OpenedInput {
    _stream: Box<dyn Send>,
    config: InputConfig,
    peaks: peaks::Reader,
    errors: InputErrors,
    receiver: Option<feed::Receiver>,
}

impl fmt::Debug for OpenedInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedInput")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl OpenedInput {
    /// Prepares the callback sinks and starts a stream using them. The returned handle is
    /// dropped on the session owner thread when this selection ends.
    ///
    /// # Errors
    /// Returns a configuration failure for zero channels or zero sample rate, or an error
    /// from the backend's build/start operation.
    pub fn start<S: Send + 'static>(
        config: InputConfig,
        open: impl FnOnce(InputSamples, InputErrors) -> Result<S, InputFailure>,
    ) -> Result<Self, InputFailure> {
        if config.channels == 0 || config.sample_rate_hz == 0 {
            return Err(InputFailure::Config);
        }
        let (writer, receiver, errors) = feed::stream();
        let (samples, peaks) = peaks::channel(config.channels, writer);
        let stream = open(samples, errors.clone())?;
        Ok(Self {
            _stream: Box::new(stream),
            config,
            peaks,
            errors,
            receiver: Some(receiver),
        })
    }

    fn await_first_block(self) -> Result<Self, InputFailure> {
        // Some backends enqueue activation: a successful play() is not proof of capture.
        // Only the owner waits. Neither the input callback nor the output engine waits here.
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            if let Some(failure) = self.errors.failure() {
                return Err(failure);
            }
            if self.peaks.has_block() {
                return Ok(self);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(InputFailure::StartTimeout);
            }
            thread::sleep(remaining.min(Duration::from_millis(2)));
        }
    }
}

pub(crate) struct Capture {
    stream: Option<OpenedInput>,
    backend: Option<Box<dyn InputBackend>>,
    status: InputStatus,
    feed: feed::Feed,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for Capture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl Capture {
    pub(crate) fn new(backend: Option<Box<dyn InputBackend>>) -> Self {
        let reason = backend.is_none().then_some(InputFailure::Disabled);
        Self {
            backend,
            stream: None,
            feed: feed::Feed::default(),
            status: InputStatus {
                reason,
                ..InputStatus::default()
            },
        }
    }

    pub(crate) fn list(&mut self) -> Result<Vec<InputDevice>, RequestError> {
        let backend = self
            .backend
            .as_mut()
            .ok_or_else(|| InputFailure::Disabled.request_error())?;
        let mut devices = backend.list().map_err(InputFailure::request_error)?;
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(devices
            .chunk_by(|a, b| a.id == b.id)
            .filter_map(|group| match group {
                [device] => Some(device.clone()),
                _ => None,
            })
            .collect())
    }

    pub(crate) fn is_selected(&self, id: &str) -> bool {
        self.stream.is_some() && self.status.selected.as_deref() == Some(id)
    }

    pub(crate) fn select(&mut self, id: String, project: &Project) -> Result<(), RequestError> {
        if self.is_selected(&id) {
            return Ok(());
        }
        self.close();
        let opened = self
            .backend
            .as_mut()
            .ok_or(InputFailure::Disabled)
            .and_then(|backend| backend.open(&id))
            .and_then(OpenedInput::await_first_block);
        self.status = InputStatus {
            selected: Some(id),
            ..InputStatus::default()
        };
        match opened {
            Ok(mut stream) => {
                self.status.state = InputState::Active;
                self.status.config = Some(stream.config);
                let receiver = stream
                    .receiver
                    .take()
                    .expect("a newly opened stream has its reader");
                self.stream = Some(stream);
                let mut feed = self.feed.lock();
                feed.install(receiver);
                self.sync(&mut feed, project, true);
                Ok(())
            }
            Err(failure) => {
                self.status.state = failure.state();
                self.status.reason = Some(failure);
                self.sync(&mut self.feed.lock(), project, true);
                Err(failure.request_error())
            }
        }
    }

    pub(crate) fn off(&mut self, project: &Project) {
        self.close();
        self.status = InputStatus {
            reason: self.backend.is_none().then_some(InputFailure::Disabled),
            ..InputStatus::default()
        };
        self.sync(&mut self.feed.lock(), project, false);
    }

    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            let mut feed = self.feed.lock();
            feed.set_channel(None);
            if let Some(route) = &mut feed.route {
                route.state = feed::device_state(InputState::Off, stream.errors.failure());
                route.sample_rate_hz = None;
            }
            drop(feed);
            drop(stream);
            self.feed.lock().remove_stream();
        }
    }

    pub(crate) fn poll(&mut self, project: &Project) -> bool {
        if let Some(failure) = self
            .stream
            .as_ref()
            .and_then(|stream| stream.errors.failure())
        {
            self.close();
            self.status.state = failure.state();
            self.status.reason = Some(failure);
            self.sync(&mut self.feed.lock(), project, false);
            return true;
        }
        false
    }

    pub(crate) fn attach(
        &self,
        track: String,
        project: &Project,
    ) -> Result<InputReader, RequestError> {
        self.attach_route(|| {
            let key = project.track(&track)?.key();
            Ok((Some(key), self.route(track, project)))
        })
    }

    pub(crate) fn require_enabled(&self) -> Result<(), RequestError> {
        self.backend
            .as_ref()
            .map(|_| ())
            .ok_or_else(|| InputFailure::Disabled.request_error())
    }

    pub(crate) fn attach_channel(&self, channel: NonZeroU16) -> Result<InputReader, RequestError> {
        self.require_enabled()?;
        self.attach_route(|| {
            let route = self.channel_route(String::new(), Some(channel));
            match route.state {
                InputRouteState::Active => Ok((None, route)),
                InputRouteState::DeviceUnavailable(failure) => Err(failure.request_error()),
                InputRouteState::ChannelUnavailable => Err(RequestError::new(
                    "cue_channel_unavailable",
                    format!("The selected input has no channel {channel}."),
                    "Check the channel count with fast-forward input status.",
                )),
                _ => Err(RequestError::new(
                    "cue_no_input",
                    "Cues need a selected input.",
                    "Run fast-forward input list, then fast-forward input select ID.",
                )),
            }
        })
    }

    fn attach_route(
        &self,
        resolve: impl FnOnce() -> Result<(Option<TrackKey>, InputRoute), RequestError>,
    ) -> Result<InputReader, RequestError> {
        let mut feed = self.feed.lock();
        if feed.attached {
            return Err(RequestError::new(
                "input_busy",
                "An input reader is already attached.",
                "Release the existing input reader first.",
            ));
        }
        let (track, route) = resolve()?;
        feed.track = track;
        feed.direct_channel = if track.is_none() { route.channel } else { None };
        feed.attached = true;
        feed.set_route(route);
        Ok(self.feed.reader())
    }

    pub(crate) fn project_changed(&self, project: &Project, replaced: bool) {
        self.sync(&mut self.feed.lock(), project, replaced);
    }

    fn sync(&self, feed: &mut feed::ReadSide, project: &Project, force: bool) {
        if let Some(old) = feed.route.as_mut().filter(|_| feed.attached) {
            if let Some(channel) = feed.direct_channel {
                let route = self.channel_route(String::new(), Some(channel));
                if force || *old != route {
                    feed.set_route(route);
                }
                return;
            }
            let target = if force {
                // An explicit project open resets the reader against the new document.
                let target = project.track(&old.track).ok();
                feed.track = target.map(Track::key);
                target
            } else {
                feed.track.and_then(|key| project.track_by_key(key))
            };
            if let Some(track) = target {
                track.id().clone_into(&mut old.track);
            }
            let route = self.route_for(old.track.clone(), target);
            if force || *old != route {
                feed.set_route(route);
            }
        } else if force {
            feed.set_channel(None);
        }
    }

    pub(crate) fn route(&self, track: String, project: &Project) -> InputRoute {
        let target = project.track(&track).ok();
        self.route_for(track, target)
    }

    fn route_for(&self, track: String, target: Option<&Track>) -> InputRoute {
        let mut route = self.channel_route(track, target.and_then(Track::input_channel));
        if target.is_none() {
            route.state = InputRouteState::TrackMissing;
        }
        route
    }

    fn channel_route(&self, track: String, channel: Option<NonZeroU16>) -> InputRoute {
        let state = match (channel, self.stream.as_ref()) {
            (None, _) => InputRouteState::ChannelOff,
            (Some(channel), Some(stream)) if channel.get() > stream.config.channels => {
                InputRouteState::ChannelUnavailable
            }
            _ => feed::device_state(self.status.state, self.status.reason),
        };
        InputRoute {
            track,
            device_id: self.status.selected.clone(),
            channel,
            sample_rate_hz: self
                .stream
                .as_ref()
                .map(|stream| stream.config.sample_rate_hz),
            state,
            generation: 0,
            dropped_frames: 0,
            xruns: 0,
        }
    }

    pub(crate) fn status(&self, project: &Project) -> InputStatus {
        let mut status = self.status.clone();
        let counts = self.feed.lock().diagnostics();
        status.generation = counts.generation;
        status.dropped_frames = counts.dropped_frames;
        status.xruns = counts.xruns;
        status.peaks_dbfs = self.stream.as_ref().map_or_else(
            || {
                status
                    .config
                    .map_or_else(Vec::new, |config| vec![None; usize::from(config.channels)])
            },
            |stream| stream.peaks.dbfs(),
        );
        let active_peaks = if status.state == InputState::Active {
            status.peaks_dbfs.as_slice()
        } else {
            &[]
        };
        status.tracks = project
            .tracks()
            .iter()
            .map(|track| TrackInputStatus::resolve(track, active_peaks))
            .collect();
        status
    }
}
