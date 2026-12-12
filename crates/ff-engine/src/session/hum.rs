//! The session owner is the sole detector worker. Neither audio callback reads the project.

use std::{fmt, num::NonZeroU16};

use ff_core::{Project, TrackKey};
use ff_dsp::{HumAnalysis, HumSpan, PitchDetector};
use serde::{Deserialize, Serialize};

use crate::{
    RequestError,
    input::{Capture, InputFailure, InputReader, InputRoute, InputRouteState, RecentInput},
    live::{EngineInput, HumClock, HumStamp, HumWorker},
};

const CHUNK: usize = 512;
const CHUNKS_PER_POLL: usize = 8;

/// Whether the live session is listening for hummed notes.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HumMode {
    /// Hum is disabled.
    #[default]
    Off,
    /// Hum is attached to the selected device and assigned channel.
    Active,
    /// The binding was lost and must be explicitly enabled again.
    Lost,
}

impl fmt::Display for HumMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Active => "active",
            Self::Lost => "lost",
        })
    }
}

/// Why the former binding can no longer be used.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum HumReason {
    /// A project or session command changed the binding.
    Binding(HumBindingChange),
    /// The capture backend invalidated the stream.
    Input(InputFailure),
}

/// A control-side change requiring explicit re-enable.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HumBindingChange {
    /// The project was replaced, even if the track IDs were reused.
    ProjectReplaced,
    /// The armed note track changed or was removed.
    ArmChanged,
    /// The bound track's channel assignment changed.
    ChannelChanged,
    /// The selected capture device was changed or switched off.
    SelectionChanged,
}

impl fmt::Display for HumReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(failure) => failure.fmt(f),
            Self::Binding(change) => f.write_str(match change {
                HumBindingChange::ProjectReplaced => "The project was replaced.",
                HumBindingChange::ArmChanged => "The armed note track changed.",
                HumBindingChange::ChannelChanged => "The assigned input channel changed.",
                HumBindingChange::SelectionChanged => "The input device selection changed.",
            }),
        }
    }
}

/// Live diagnostics only; never stored in the project or its edit history.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct HumStatus {
    /// Off, active, or lost pending explicit re-enable.
    pub mode: HumMode,
    /// Why the last binding was lost, if applicable.
    pub reason: Option<HumReason>,
    /// Bound track (last bound track if lost).
    pub track: Option<String>,
    /// Explicit selection (last selected device if lost).
    pub device_id: Option<String>,
    /// Assigned 1-based input channel.
    pub channel: Option<NonZeroU16>,
    /// Actual capture rate, not playback rate.
    pub sample_rate_hz: Option<u32>,
    /// Most recent generation seen on the binding.
    pub generation: Option<u64>,
    /// MIDI pitch currently held by the monitor and recorder.
    pub held_pitch: Option<u8>,
    /// Latest analysis on the active capture route, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis: Option<HumAnalysis>,
    /// Known frames discarded since enabling this binding.
    pub dropped_frames: u64,
    /// Edge-ring overflows and attacks refused by the recorder.
    pub dropped_edges: u64,
    /// Active hum takes exclusive control of keyboard input on the armed track.
    pub exclusive_midi: bool,
}

#[derive(Debug, Default)]
pub(super) struct HumInput {
    status: HumStatus,
    active: Option<Attachment>,
}

#[derive(Debug)]
struct Attachment {
    track: TrackKey,
    reader: InputReader,
    worker: HumWorker,
    clock: HumClock,
    stamp: Option<HumStamp>,
    fresh: bool,
    initial_drops: u64,
    discarded: u64,
}

impl Attachment {
    fn discard(&mut self) {
        self.discarded += self.reader.discard_pending() as u64;
        self.fresh = true;
    }

    fn resync(&mut self) {
        self.worker.discontinuity();
        self.discard();
        self.stamp = None;
    }

    fn drain(&mut self, rate: u32, generation: u64) {
        let stamp = self.clock.stamp();
        if stamp.is_none() || (self.stamp.is_some() && self.stamp != stamp) {
            // A transport boundary invalidates PCM already in flight or queued.
            self.discard();
        }
        self.stamp = stamp;
        let Some(stamp) = stamp else { return };
        let mut samples = [0.0; CHUNK];
        for _ in 0..CHUNKS_PER_POLL {
            match self
                .reader
                .try_read_recent(&mut samples, u64::from(rate) / 10)
            {
                Some(RecentInput::Span(span)) => {
                    if span.generation != generation || (span.discontinuity && !self.fresh) {
                        self.discarded += span.frames as u64;
                        self.resync();
                        break;
                    }
                    self.fresh = false;
                    self.worker.push(
                        stamp,
                        HumSpan {
                            generation,
                            first_frame: span.first_frame,
                            rate,
                            discontinuity: false,
                            samples: &samples[..span.frames],
                        },
                    );
                    if self.clock.stamp() != Some(stamp) {
                        self.discard();
                        break;
                    }
                }
                Some(RecentInput::Discarded(frames)) => {
                    self.discarded += frames as u64;
                    self.resync();
                    break;
                }
                // A contended reader is not a route change or silence. Retry on the next poll.
                None => break,
            }
        }
    }

    fn dropped_frames(&self, route: &InputRoute) -> u64 {
        self.discarded
            + self.reader.skipped_frames()
            + route.dropped_frames.saturating_sub(self.initial_drops)
    }
}

impl HumInput {
    pub(super) fn status(&self) -> HumStatus {
        let mut status = self.status.clone();
        if let Some(active) = &self.active {
            status.held_pitch = active.worker.held_pitch();
            status.analysis = active.worker.analysis();
            status.dropped_edges = active.worker.dropped();
        }
        status
    }

    pub(super) fn active(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn enable(
        &mut self,
        engine: &mut EngineInput,
        capture: &Capture,
        project: &Project,
        live_output: bool,
    ) -> Result<HumStatus, RequestError> {
        if !live_output {
            return Err(RequestError::new(
                "hum_no_audio",
                "Hum needs live audio output.",
                "Start fast-forward serve without --no-audio and check fast-forward status for an output device.",
            ));
        }
        if self.active() {
            return Ok(self.status());
        }
        let track = engine.armed().ok_or_else(|| {
            RequestError::new(
                "hum_no_note_track",
                "No note track is armed.",
                "Add a note track or use fast-forward track arm.",
            )
        })?;
        let key = project.note_track(track)?.key();
        ready_rate(&capture.route(track.into(), project))?;
        if engine.recording() {
            return Err(hum_busy());
        }
        let reader = capture.attach(track.into(), project)?;
        let route = reader.snapshot().ok_or_else(route_changed)?;
        let rate = ready_rate(&route)?;
        let validity = reader.validity().ok_or_else(route_changed)?;
        let worker = engine.attach_hum(Some(validity)).ok_or_else(hum_busy)?;
        let clock = worker.clock();
        self.status = HumStatus {
            mode: HumMode::Active,
            track: Some(route.track),
            device_id: route.device_id,
            channel: route.channel,
            sample_rate_hz: Some(rate),
            generation: Some(route.generation),
            exclusive_midi: true,
            ..HumStatus::default()
        };
        self.active = Some(Attachment {
            track: key,
            reader,
            worker,
            clock,
            stamp: None,
            fresh: true,
            initial_drops: route.dropped_frames,
            discarded: 0,
        });
        Ok(self.status())
    }

    pub(super) fn disable(&mut self, engine: &mut EngineInput) -> HumStatus {
        engine.disable_hum();
        self.active = None;
        self.status = HumStatus::default();
        self.status()
    }

    pub(super) fn lose(&mut self, engine: &mut EngineInput, reason: HumReason) {
        if let Some(active) = self.active.take() {
            engine.disable_hum();
            if let Some(route) = active.reader.snapshot() {
                self.status.generation = Some(route.generation);
                self.status.dropped_frames = active.dropped_frames(&route);
            }
            self.status.mode = HumMode::Lost;
            self.status.reason = Some(reason);
            self.status.dropped_edges = active.worker.dropped();
            self.status.exclusive_midi = false;
        }
    }

    pub(super) fn project_changed(
        &mut self,
        engine: &mut EngineInput,
        project: &Project,
        opened: bool,
    ) {
        let Some(active) = &self.active else { return };
        let change = if opened {
            HumBindingChange::ProjectReplaced
        } else if let Some(track) = project.track_by_key(active.track) {
            if track.input_channel() == self.status.channel {
                self.status.track = Some(track.id().to_owned());
                return;
            }
            HumBindingChange::ChannelChanged
        } else {
            HumBindingChange::ArmChanged
        };
        self.lose(engine, HumReason::Binding(change));
    }

    /// Returns true if a control transition should be published to subscribers.
    pub(super) fn poll(&mut self, engine: &mut EngineInput) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        let Some(route) = active.reader.snapshot() else {
            return false;
        };
        if route.state != InputRouteState::Active {
            let reason = match route.state {
                InputRouteState::DeviceUnavailable(failure) => HumReason::Input(failure),
                _ => HumReason::Binding(HumBindingChange::SelectionChanged),
            };
            self.lose(engine, reason);
            return true;
        }
        let changed = self.status.generation != Some(route.generation);
        if changed {
            active.resync();
            self.status.generation = Some(route.generation);
        } else if let Some(rate) = self.status.sample_rate_hz {
            active.drain(rate, route.generation);
        }
        // Capture can publish drops during the drain, so this count is a lower bound until the next poll.
        self.status.dropped_frames = active.dropped_frames(&route);
        changed
    }
}

fn hum_busy() -> RequestError {
    RequestError::new(
        "hum_busy",
        "Hum cannot attach during a take.",
        "Stop recording, then retry fast-forward hum enable.",
    )
}

fn route_changed() -> RequestError {
    RequestError::new(
        "hum_input_unavailable",
        "The input route changed before hum could attach.",
        "Check fast-forward input status, then retry fast-forward hum enable.",
    )
}

fn ready_rate(route: &InputRoute) -> Result<u32, RequestError> {
    let hint = match route.state {
        InputRouteState::Active => {
            return route
                .sample_rate_hz
                .filter(|rate| PitchDetector::supports_rate(*rate))
                .ok_or_else(|| {
                    RequestError::new(
                        "hum_input_rate",
                        "Hum needs an input rate from 32000 to 96000 Hz.",
                        "Select a device with a supported rate and check fast-forward input status.",
                    )
                });
        }
        InputRouteState::DeviceOff => "Select an input explicitly with fast-forward input select.",
        InputRouteState::DeviceUnavailable(_) => {
            "Check fast-forward input status and explicitly select a working input."
        }
        InputRouteState::TrackMissing => "Add and arm a note track first.",
        InputRouteState::ChannelOff | InputRouteState::ChannelUnavailable => {
            "Assign an available channel to the armed track with fast-forward track input."
        }
    };
    Err(RequestError::new(
        "hum_input_unavailable",
        "The armed note track has no ready input route.",
        hint,
    ))
}
