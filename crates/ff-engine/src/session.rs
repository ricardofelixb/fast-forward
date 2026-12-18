use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, mpsc},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use ff_core::{
    AbSide, CatalogKind, ClapSound, Command, CommandError, DetectorSource, Document, EditPhase,
    GestureId, InsertEffect, Kind, LIBRARY_PREFIX, Outcome, Pitch, Project, Ticks, Track, TrackKey,
};
use ff_dsp::{
    EqSpectrumTap, LiveSpectrum, METER_SLOTS, MeterBank, MeterFrame, MeterReading, SpectrumReading,
    StripLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Reply, Request, RequestError,
    audio::{AudioOptions, AudioOutput, AudioStatus, SimulatedOutput},
    controller::ControllerStatus,
    edits::{execute_batch_with, execute_edit_with},
    history::Window,
    input::{Capture, InputBackend, InputReader, InputStatus, cpal_input},
    live::{
        Assignments, EngineInput, LiveEngine, PluginCapture, TransportCommand, TransportStatus,
    },
    media,
    midi::{MidiRouter, MidiStatus, Ports},
    query,
    sound_library::{self, Library},
    transport::Playhead,
};

mod ab;
mod cue;
mod hum;

pub use ab::AbStatus;
use ab::{AbComparison, RESOLVE_HINT, audition_project};
use hum::HumInput;
pub use hum::{HumBindingChange, HumMode, HumReason, HumStatus};

/// The running project's identity and edit history.
#[expect(
    clippy::struct_excessive_bools,
    reason = "status exposes independent flags as booleans for wire clients"
)]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Status {
    /// Location of the project, if it has one.
    pub project_path: Option<PathBuf>,
    /// Name of the project.
    pub name: String,
    /// Current revision of the document.
    pub revision: u64,
    /// Whether the session has unsaved changes or an unresolved comparison.
    pub dirty: bool,
    /// Open comparison and its audition side, or null.
    #[serde(default)]
    pub ab: Option<AbStatus>,
    /// Number of available undo steps.
    pub undo_depth: usize,
    /// Number of available redo steps.
    pub redo_depth: usize,
    /// Process owning the document.
    pub pid: u32,
    /// Current playback position and settings.
    pub transport: TransportStatus,
    /// Track listening to the keyboard.
    pub armed: Option<String>,
    /// Whether the session is counting in or recording a MIDI take.
    pub recording: bool,
    /// Whether the playback metronome is enabled.
    pub click: bool,
    /// Whether recording from stop starts with a four-beat count-in.
    #[serde(default)]
    pub count_in: bool,
    /// MIDI inputs, or null when disabled.
    pub midi: Option<MidiStatus>,
    /// State of the supported hardware controller, separate from MIDI input.
    #[serde(default)]
    pub controller: ControllerStatus,
    /// Output device, if open.
    pub audio: Option<AudioStatus>,
    /// Why no device is open, when running silently.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_reason: Option<String>,
    /// The live capture selection and its latest channel levels.
    #[serde(default)]
    pub input: InputStatus,
    /// Live hum binding and receive diagnostics.
    #[serde(default)]
    pub hum: HumStatus,
    /// Sorted project-relative paths that could not be loaded for playback.
    #[serde(default)]
    pub missing_audio: Vec<String>,
    /// CLAP activation failures keyed by track ID (instruments) or effect ID (inserts and returns).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin_errors: BTreeMap<String, String>,
}

/// Starts the thread that owns the live project.
#[derive(Debug)]
pub struct Session {
    document: Document,
    load_generation: u64,
    project_path: Option<PathBuf>,
    saved_revision: Option<u64>,
    ab: Option<AbComparison>,
    match_job: Option<ab::MatchJob>,
    quit: bool,
    output: AudioOutput,
    live_output: bool,
    input: Capture,
    hum: HumInput,
    cues: cue::Cues,
    engine: EngineInput,
    midi: Option<Ports>,
    eq_tap: Option<Arc<EqSpectrumTap>>,
    controller: Arc<RwLock<ControllerStatus>>,
    editor_transport: mpsc::SyncSender<()>,
    capture_error: Option<RequestError>,
}

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) project: Arc<Project>,
    pub(crate) load_generation: u64,
    pub(crate) status: Status,
    pub(crate) playhead: Arc<Playhead>,
    waveforms: Arc<BTreeMap<String, Arc<media::Peaks>>>,
    quitting: bool,
}

impl Snapshot {
    pub(crate) fn counting_in(&self) -> bool {
        self.status.recording && !self.status.transport.playing
    }
}

type Callback = Box<dyn Fn(&Status) + Send>;

enum RequestMode {
    Current,
    Generation(u64),
    Gesture(GestureId, Option<Box<SoundGuard>>),
}

struct SoundGuard {
    track: TrackKey,
    sound: ClapSound,
    applied: mpsc::SyncSender<ClapSound>,
}

enum Message {
    Execute(Request, RequestMode, mpsc::SyncSender<Reply>),
    Shutdown,
    Subscribe(Callback),
    Status(mpsc::SyncSender<Status>),
    SoundSnapshot(
        Option<u64>,
        mpsc::SyncSender<Result<Snapshot, RequestError>>,
    ),
    History {
        seconds: f64,
        cue: Option<String>,
        generation: Option<u64>,
        reply: mpsc::SyncSender<Result<HistoryReply, RequestError>>,
    },
    AttachInput(String, mpsc::SyncSender<Result<InputReader, RequestError>>),
    AttachMidi(mpsc::SyncSender<MidiRouter>),
}

struct HistoryReply {
    status: Status,
    window: Window,
    cue: Option<Value>,
}

/// A cloneable connection to the document owner.
#[derive(Clone, Debug)]
pub struct SessionHandle {
    send: mpsc::Sender<Message>,
    owner: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
    snapshot: Arc<RwLock<Snapshot>>,
    controller: Arc<RwLock<ControllerStatus>>,
    meters: Option<Arc<MeterBank>>,
    eq_tap: Option<Arc<EqSpectrumTap>>,
}

impl Session {
    /// Loads the given project, or starts with an empty project, then spawns its owner.
    ///
    /// # Errors
    /// Returns an error if the file cannot be loaded or the thread cannot be spawned.
    pub fn start(project_path: Option<PathBuf>) -> Result<SessionHandle> {
        Self::start_with_options(
            project_path,
            AudioOptions::from_preference(None, false),
            false,
        )
    }

    /// Starts the session with explicit audio and MIDI options, using an empty project if no file is given.
    ///
    /// # Errors
    /// Returns an error if the project, audio clock or session cannot start.
    pub fn start_with_options(
        project_path: Option<PathBuf>,
        audio: AudioOptions,
        no_midi: bool,
    ) -> Result<SessionHandle> {
        Self::start_with_audio(
            project_path,
            audio,
            no_midi,
            || Project::new("Untitled"),
            cpal_input(),
            false,
            AudioOutput::open_with_audio,
        )
    }

    /// Loads a project file or starts an untitled project with the user-facing starter tracks.
    ///
    /// # Errors
    /// Returns an error if the project, audio clock or session cannot start.
    pub fn open_with_options(
        project_path: Option<PathBuf>,
        audio: AudioOptions,
        no_midi: bool,
    ) -> Result<SessionHandle> {
        Self::start_with_audio(
            project_path,
            audio,
            no_midi,
            || Project::with_starter_tracks("Untitled"),
            cpal_input(),
            false,
            AudioOutput::open_with_audio,
        )
    }

    /// Starts a session on the silent output clock without MIDI, using an injected input backend.
    ///
    /// # Errors
    /// Returns an error if the project, silent clock, or session cannot start.
    pub fn start_with_input(
        project_path: Option<PathBuf>,
        no_audio: bool,
        backend: impl InputBackend + 'static,
    ) -> Result<SessionHandle> {
        Self::start_with_audio(
            project_path,
            AudioOptions {
                no_audio,
                ..AudioOptions::default()
            },
            true,
            || Project::new("Untitled"),
            backend,
            true,
            |project, options, meters, eq_tap, path| {
                let (engine, mut input) = LiveEngine::new_with_plugins(
                    project,
                    ff_dsp::SAMPLE_RATE,
                    meters,
                    path,
                    !options.no_audio,
                );
                let engine = engine.with_eq_tap(eq_tap);
                let reason = if options.no_audio {
                    "disabled by --no-audio"
                } else {
                    "simulated output"
                };
                let engine = if options.no_audio {
                    engine
                } else {
                    engine.with_history(&mut input)
                };
                Ok((AudioOutput::silent(engine, options.buffer, reason)?, input))
            },
        )
    }

    /// Starts a session with an injected input backend and a manually driven output clock.
    /// It opens no audio or MIDI device of its own.
    ///
    /// # Errors
    /// Returns an error when the project or session cannot start, or the rate is zero.
    pub fn start_with_simulated_audio(
        path: Option<PathBuf>,
        backend: impl InputBackend + 'static,
        rate: u32,
        clock: impl Fn() -> std::time::Instant + Send + Sync + 'static,
    ) -> Result<(SessionHandle, SimulatedOutput)> {
        anyhow::ensure!(rate > 0, "simulation needs a nonzero rate");
        let mut driver = None;
        let session = Self::start_with_audio(
            path,
            AudioOptions::default(),
            true,
            || Project::new("Untitled"),
            backend,
            true,
            |project, _, meters, eq_tap, path| {
                let (engine, mut input) =
                    LiveEngine::new_with_plugins(project, rate, meters, path, false);
                let engine = engine.with_eq_tap(eq_tap).with_history(&mut input);
                let (output, handle) = AudioOutput::simulated(engine, clock);
                driver = Some(handle);
                Ok((output, input))
            },
        )?;
        Ok((
            session,
            driver.context("opening a simulated session must return its driver")?,
        ))
    }

    fn start_with_audio(
        project_path: Option<PathBuf>,
        audio: AudioOptions,
        no_midi: bool,
        untitled: impl FnOnce() -> Project,
        backend: impl InputBackend + 'static,
        simulated_output: bool,
        open: impl FnOnce(
            &Project,
            AudioOptions,
            Arc<MeterBank>,
            Arc<EqSpectrumTap>,
            Option<&Path>,
        ) -> Result<(AudioOutput, EngineInput)>,
    ) -> Result<SessionHandle> {
        let project_path = project_path.map(std::path::absolute).transpose()?;
        let project = project_path
            .as_deref()
            .map_or_else(|| Ok(untitled()), load)?;
        let meters = Arc::new(MeterBank::default());
        let eq_tap = Arc::new(EqSpectrumTap::default());
        let (output, mut engine) = open(
            &project,
            audio,
            Arc::clone(&meters),
            Arc::clone(&eq_tap),
            project_path.as_deref(),
        )?;
        let midi = (!no_midi).then(|| Ports::open(&mut engine));
        let input_backend =
            (!audio.no_audio).then(|| -> Box<dyn InputBackend> { Box::new(backend) });
        let controller = Arc::new(RwLock::new(ControllerStatus::default()));
        // The CLAP owner must not wait for a session that can be waiting on it.
        let (editor_transport, editor_keys) = mpsc::sync_channel(8);
        let eq_tap = (!audio.no_audio).then_some(eq_tap);
        let session = Self {
            controller: Arc::clone(&controller),
            editor_transport,
            document: Document::new(project),
            load_generation: 0,
            project_path,
            saved_revision: Some(0),
            ab: None,
            match_job: None,
            quit: false,
            live_output: !audio.no_audio && (simulated_output || output.status().is_some()),
            output,
            input: Capture::new(input_backend),
            hum: HumInput::default(),
            cues: cue::Cues::default(),
            engine,
            midi,
            eq_tap: eq_tap.clone(),
            capture_error: None,
        };
        let snapshot = Arc::new(RwLock::new(session.snapshot()));
        let published = Arc::clone(&snapshot);
        let (send, receive) = mpsc::channel();
        let meters = (!audio.no_audio).then_some(meters);
        let published_meters = meters.clone();
        let owner = thread::Builder::new()
            .name("ff-session".into())
            .spawn(move || {
                session.run(
                    &receive,
                    &editor_keys,
                    &published,
                    published_meters.as_deref(),
                );
            })?;
        Ok(SessionHandle {
            send,
            owner: Arc::new(Mutex::new(Some(owner))),
            snapshot,
            controller,
            meters,
            eq_tap,
        })
    }

    fn run(
        mut self,
        receive: &mpsc::Receiver<Message>,
        editor_keys: &mpsc::Receiver<()>,
        published: &RwLock<Snapshot>,
        published_meters: Option<&MeterBank>,
    ) {
        let mut callbacks: Vec<Callback> = Vec::new();
        let mut meters_active = false;
        loop {
            self.engine.reclaim();
            if let Some(midi) = &mut self.midi {
                midi.poll();
            }
            self.poll_recording(published, &callbacks);
            if editor_keys.try_recv().is_ok() {
                self.toggle_editor_transport(published, &callbacks);
            }
            if let Some(bank) = published_meters {
                self.notify_meter_onset(bank, &mut meters_active, &callbacks);
            }
            let message = receive.recv_timeout(self.poll_interval());
            // A failed background capture must not consume an unrelated request.
            // A/B commands that need those bytes retry capture and report the error directly.
            let plugin_edit = self.poll_ab_plugin_edits().unwrap_or(false);
            let match_changed = self.poll_ab_match();
            if self.poll_status(published) || plugin_edit || match_changed {
                self.publish(published, &callbacks);
            }
            match message {
                Ok(Message::Subscribe(callback)) => callbacks.push(callback),
                Ok(Message::Status(reply)) => {
                    let _sent = reply.send(self.status());
                }
                Ok(Message::SoundSnapshot(generation, reply)) => {
                    let _sent = reply.send(self.sound_snapshot(generation));
                }
                Ok(Message::History {
                    seconds,
                    cue,
                    generation,
                    reply,
                }) => {
                    let _sent =
                        reply.send(self.history_window(seconds, cue.as_deref(), generation));
                }
                Ok(Message::AttachInput(track, respond)) => {
                    let project = audition_project(&self.document, self.ab.as_ref());
                    let reader = self.input.attach(track, project);
                    let _sent = respond.send(reader);
                }
                Ok(Message::AttachMidi(respond)) => {
                    let _sent = respond.send(self.engine.midi_router());
                }
                Ok(Message::Execute(request, mode, respond)) => {
                    let reply = self.handle_request(request, mode, published, &callbacks);
                    let _sent = respond.send(reply);
                    if self.quit {
                        break;
                    }
                }
                Ok(Message::Shutdown) => {
                    self.quit = true;
                    self.publish(published, &callbacks);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn poll_interval(&self) -> Duration {
        Duration::from_millis(if self.engine.recording() {
            1
        } else if self.hum.active() || self.cues.enabled {
            2
        } else {
            10
        })
    }

    fn poll_recording(&mut self, published: &RwLock<Snapshot>, callbacks: &[Callback]) {
        let revision = self.document.revision();
        if let Err(error) = self.engine.commit_recording(&mut self.document) {
            self.capture_error = Some(error.into());
        }
        if revision != self.document.revision() {
            self.refresh_ab_match();
            self.publish(published, callbacks);
        }
    }

    fn poll_status(&mut self, published: &RwLock<Snapshot>) -> bool {
        // Fence hum before capture closes a failed stream, even with no new samples.
        let hum_changed = self.hum.poll(&mut self.engine);
        if self.cues.enabled {
            if let Some(history) = &mut self.engine.history {
                history.drain();
            }
            self.cues
                .poll(self.engine.history.as_ref(), self.output.now());
        }
        let count_in_ended = self.engine.recording()
            && self.engine.status().playing
            && published
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .counting_in();
        self.input
            .poll(audition_project(&self.document, self.ab.as_ref()))
            || hum_changed
            || count_in_ended
            || self.dirty_changed(published)
    }

    fn notify_meter_onset(&self, bank: &MeterBank, active: &mut bool, callbacks: &[Callback]) {
        let was_active = std::mem::replace(active, bank.active());
        if *active && !was_active && !callbacks.is_empty() && !self.engine.status().playing {
            let status = self.status();
            for callback in callbacks {
                callback(&status);
            }
        }
    }

    fn handle_request(
        &mut self,
        request: Request,
        mode: RequestMode,
        published: &RwLock<Snapshot>,
        callbacks: &[Callback],
    ) -> Reply {
        let revision = self.document.revision();
        let saved = self.saved_revision;
        let ab = self.ab_status().cloned();
        let path = self.project_path.clone();
        let opening = matches!(&request, Request::Command(Command::Open { .. }));
        let saving = matches!(&request, Request::Command(Command::Save { .. }));
        let transport = changes_live_status(&request);
        let input_change = changes_input_status(&request);
        let mut assignments = Assignments::new();
        let reply = self.execute_reply(request, mode, &mut assignments);
        if reply.result.is_err() {
            assignments.clear();
        }
        let edited = revision != reply.revision;
        let path_changed = path != self.project_path;
        let opened = opening && reply.result.is_ok();
        let ab_changed = ab.as_ref() != self.ab_status();
        if opened || edited || ab_changed {
            self.project_changed(opened);
        }
        self.sync_engine(opened, edited, path_changed, assignments);
        if edited {
            self.refresh_ab_match();
        }
        if edited
            || ab_changed
            || saved != self.saved_revision
            || path_changed
            || opened
            || ((transport || saving) && reply.result.is_ok())
            || input_change
            || self.dirty_changed(published)
            || self.quit
        {
            self.publish(published, callbacks);
        }
        reply
    }

    fn project_changed(&mut self, opened: bool) {
        let project = audition_project(&self.document, self.ab.as_ref());
        self.hum.project_changed(&mut self.engine, project, opened);
        self.input.project_changed(project, opened);
    }

    fn sync_engine(
        &mut self,
        opened: bool,
        edited: bool,
        path_changed: bool,
        assignments: Assignments,
    ) {
        if path_changed {
            self.engine.set_project_path(self.project_path.as_deref());
        }
        if opened {
            self.cues.reset_history();
            self.engine.reset(self.document.project());
        } else if edited || path_changed {
            self.engine.update_prepared(
                audition_project(&self.document, self.ab.as_ref()),
                assignments,
                self.playback_stamp(),
            );
        }
    }

    fn status(&self) -> Status {
        let (undo_depth, redo_depth) = self.document.history_depths();
        Status {
            project_path: self.project_path.clone(),
            name: audition_project(&self.document, self.ab.as_ref())
                .name()
                .into(),
            revision: self.document.revision(),
            dirty: self.dirty(),
            ab: self.ab_status().cloned(),
            undo_depth,
            redo_depth,
            pid: std::process::id(),
            transport: self.engine.status(),
            armed: self.engine.armed().map(str::to_owned),
            recording: self.engine.recording(),
            click: self.engine.click_enabled(),
            count_in: self.engine.count_in_enabled(),
            midi: self.midi.as_ref().map(|midi| MidiStatus {
                ports: midi.list(),
                dropped: self.engine.dropped_midi(),
            }),
            controller: self
                .controller
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            audio: self.output.status(),
            audio_reason: self.output.reason().map(str::to_owned),
            input: self.input_status(),
            hum: self.hum.status(),
            missing_audio: self.engine.missing_audio(),
            plugin_errors: self.engine.plugin_errors(),
        }
    }

    fn input_status(&self) -> InputStatus {
        self.input
            .status(audition_project(&self.document, self.ab.as_ref()))
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            project: Arc::new(audition_project(&self.document, self.ab.as_ref()).clone()),
            load_generation: self.load_generation,
            status: self.status(),
            playhead: self.engine.playhead(),
            waveforms: Arc::new(self.engine.waveforms()),
            quitting: self.quit,
        }
    }

    fn publish(&self, published: &RwLock<Snapshot>, callbacks: &[Callback]) {
        let next = self.snapshot();
        let status = next.status.clone();
        *published
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
        for callback in callbacks {
            callback(&status);
        }
    }

    fn dirty(&self) -> bool {
        self.ab.is_some()
            || self.saved_revision != Some(self.document.revision())
            || self.engine.plugins_dirty(self.document.project())
    }

    fn dirty_changed(&self, published: &RwLock<Snapshot>) -> bool {
        published
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
            .dirty
            != self.dirty()
    }

    fn history_window(
        &mut self,
        seconds: f64,
        cue_id: Option<&str>,
        generation: Option<u64>,
    ) -> Result<HistoryReply, RequestError> {
        if generation.is_some_and(|expected| expected != self.load_generation) {
            return Err(project_changed());
        }
        let now = self.output.now();
        let cue = cue_id.map(|id| self.cues.select(id, now)).transpose()?;
        let history = self.engine.history.as_mut().ok_or_else(|| {
            RequestError::new(
                "listen_no_history",
                "This session has no audio output, so nothing was captured.",
                "Start fast-forward serve without --no-audio.",
            )
        })?;
        let (window, cue) = if let Some(cue) = cue {
            let window = history
                .cue_window(cue.heard, cue.at, now, seconds)
                .ok_or_else(|| cue::expired(cue_id.expect("a selected cue has an ID request")))?;
            let first = window
                .segments
                .first()
                .expect("nonempty history has a segment")
                .first;
            let offset = (cue.heard.frame as f64 - first as f64) / f64::from(window.rate);
            (window, Some(cue.listen(offset)))
        } else {
            let window = history.window(seconds).ok_or_else(|| {
                RequestError::new(
                    "listen_no_history",
                    "Nothing has played since the session started or the project was opened.",
                    "Play the song, then run fast-forward listen --last 30.",
                )
            })?;
            (window, None)
        };
        Ok(HistoryReply {
            status: self.status(),
            window,
            cue,
        })
    }

    fn sound_snapshot(&mut self, generation: Option<u64>) -> Result<Snapshot, RequestError> {
        if generation.is_some_and(|expected| expected != self.load_generation) {
            return Err(project_changed());
        }
        let mut view = self.snapshot();
        if !self.ab_status().is_some_and(|ab| ab.side == AbSide::A) {
            let captures = self.engine.capture_plugins(&view.project, |_, _, _| true)?;
            apply_captures(Arc::make_mut(&mut view.project), &captures);
        }
        Ok(view)
    }

    fn preserve_captures(&mut self, captures: &[PluginCapture]) {
        for capture in captures {
            if let Some(bytes) = &capture.state.bytes {
                self.document
                    .capture_clap_target(&capture.key, &capture.sound, bytes);
            }
        }
    }

    fn execute_reply(
        &mut self,
        mut request: Request,
        mode: RequestMode,
        assignments: &mut Assignments,
    ) -> Reply {
        let stale = match &mode {
            RequestMode::Generation(expected) => *expected != self.load_generation,
            RequestMode::Gesture(_, Some(guard)) => {
                let track = self
                    .document
                    .project()
                    .track_by_key(guard.track)
                    .filter(|track| {
                        track
                            .clap_sound()
                            .is_some_and(|sound| sound.same_revision(&guard.sound))
                    });
                match (track, &mut request) {
                    (
                        Some(track),
                        Request::Command(
                            Command::PluginParamSet { target, .. }
                            | Command::PluginPresetLoad { target, .. },
                        ),
                    ) => {
                        track.id().clone_into(target);
                        false
                    }
                    _ => true,
                }
            }
            _ => false,
        };
        if stale {
            return Reply {
                result: Err(project_changed()),
                revision: self.document.revision(),
                soloed: None,
                limiter: None,
            };
        }
        let solo_track = match &request {
            Request::Command(Command::TrackSolo { track, .. }) => Some(track.clone()),
            _ => None,
        };
        let limiter_edit = matches!(request, Request::Command(Command::MasterLimiter { .. }));
        let gesture = match &mode {
            RequestMode::Gesture(id, _) => Some(*id),
            RequestMode::Current | RequestMode::Generation(_) => None,
        };
        let result = self.execute(request, gesture, assignments);
        if result.is_ok()
            && let RequestMode::Gesture(_, Some(target)) = mode
            && let Some(sound) = self
                .document
                .project()
                .track_by_key(target.track)
                .and_then(Track::clap_sound)
        {
            let _sent = target.applied.send(sound.clone());
        }
        // Capture toggle results before another client can edit the project.
        let soloed = solo_track
            .filter(|_| result.is_ok())
            .and_then(|id| self.document.project().track(&id).ok())
            .map(Track::soloed);
        let limiter =
            (limiter_edit && result.is_ok()).then(|| self.document.project().master().limiter);
        Reply {
            result,
            revision: self.document.revision(),
            soloed,
            limiter,
        }
    }

    fn execute(
        &mut self,
        request: Request,
        gesture: Option<GestureId>,
        assignments: &mut Assignments,
    ) -> Result<Value, RequestError> {
        // Audio controls do not consume MIDI recording errors or prepare project edits.
        let request = match request {
            Request::Command(Command::AudioBuffer { frames }) => {
                let audio = self.output.reopen(frames).map_err(|error| {
                    RequestError::new(
                        "audio_buffer",
                        format!("Could not set the output buffer to {frames} frames: {error:#}"),
                        "Check the output device or try a different buffer size.",
                    )
                })?;
                if let Some(history) = &mut self.engine.history {
                    history.invalidate();
                }
                self.cues.reset_history();
                return Ok(json!(audio));
            }
            Request::Command(Command::InputList) => return Ok(json!(self.input.list()?)),
            Request::Command(Command::InputStatus) => return Ok(json!(self.input_status())),
            Request::Command(Command::InputSelect { device_id }) => {
                if !self.input.is_selected(&device_id) {
                    self.hum_lost(HumBindingChange::SelectionChanged);
                    self.cues.detach(false);
                }
                self.input.select(
                    device_id,
                    audition_project(&self.document, self.ab.as_ref()),
                )?;
                return Ok(json!(self.input_status()));
            }
            Request::Command(Command::InputOff) => {
                self.hum_lost(HumBindingChange::SelectionChanged);
                self.cues.detach(false);
                self.input
                    .off(audition_project(&self.document, self.ab.as_ref()));
                return Ok(json!(self.input_status()));
            }
            Request::Command(Command::CueEnable { channel, gain_db }) => {
                self.cues.enable(
                    &mut self.input,
                    channel,
                    gain_db.unwrap_or_default(),
                    self.live_output,
                    self.hum.active(),
                )?;
                return Ok(self.cues.status(self.output.now()));
            }
            Request::Command(Command::CueDisable | Command::CueList) => {
                if matches!(request, Request::Command(Command::CueDisable)) {
                    self.cues.disable();
                }
                return Ok(self.cues.status(self.output.now()));
            }
            Request::Command(Command::HumEnable) => {
                if self.cues.enabled {
                    return Err(cue::busy("cue"));
                }
                return Ok(json!(self.hum.enable(
                    &mut self.engine,
                    &self.input,
                    audition_project(&self.document, self.ab.as_ref()),
                    self.live_output
                )?));
            }
            Request::Command(Command::HumDisable) => {
                return Ok(json!(self.hum.disable(&mut self.engine)));
            }
            Request::Command(Command::HumStatus) => return Ok(json!(self.hum.status())),
            Request::Command(Command::PluginInfo { target }) => return self.plugin_info(&target),
            Request::Command(Command::AbStatus) => return Ok(self.ab_reply()),
            Request::Command(Command::AbStart { title }) => return self.ab_start(title),
            Request::Command(Command::AbSwitch { side }) => return self.ab_switch(side),
            Request::Command(Command::AbMatch { on }) => return self.ab_match(on),
            Request::Command(command @ (Command::AbKeep | Command::AbDiscard)) => {
                return self.ab_finish(command == Command::AbKeep);
            }
            request => request,
        };
        let project = audition_project(&self.document, self.ab.as_ref());
        if let Request::Command(command) = &request
            && let Some(reply) = query::parameter_query(project, command, |id, sound| {
                self.engine
                    .plugin_state_handle(&project.clap_key(id), sound)
            })
        {
            return reply;
        }
        if matches!(request, Request::Command(Command::Save { .. })) {
            self.guard_ab_save()?;
        }
        if let Some(error) = self.capture_error.take() {
            return Err(error);
        }
        match request {
            Request::Batch(commands) => self.execute_live_batch(commands, gesture, assignments),
            Request::Command(command) => {
                self.guard_recording_edit(&command)?;
                self.execute_command(command, gesture, assignments)
            }
        }
    }

    fn execute_command(
        &mut self,
        command: Command,
        gesture: Option<GestureId>,
        assignments: &mut Assignments,
    ) -> Result<Value, RequestError> {
        match command {
            Command::MidiList => Ok(self.midi.as_mut().map_or_else(
                || json!([]),
                |midi| {
                    midi.refresh();
                    json!(midi.list())
                },
            )),
            Command::MidiRescan => {
                if let Some(midi) = &mut self.midi {
                    midi.rescan(&mut self.engine);
                }
                Ok(json!({"command":"midi rescan"}))
            }
            Command::MidiConnect { port } => {
                let midi = self.midi.as_mut().ok_or_else(|| {
                    RequestError::new(
                        "midi_disabled",
                        "MIDI is disabled. Available ports: none.",
                        "Start fast-forward serve without --no-midi.",
                    )
                })?;
                midi.connect(&port, &mut self.engine)?;
                Ok(json!({"command":"midi connect"}))
            }
            Command::TrackArm { track } => {
                audition_project(&self.document, self.ab.as_ref()).note_track(&track)?;
                if self.engine.armed() != Some(&track) {
                    self.finish_recording()?;
                    self.hum_lost(HumBindingChange::ArmChanged);
                    self.engine.arm(&track);
                }
                Ok(json!({"command":"track arm"}))
            }
            Command::PatchAudition {
                patch,
                pitch,
                vel,
                length,
                track,
            } => self.audition_patch(&patch, pitch, vel, length, track.as_deref()),
            Command::KitAudition { kit, pad } => self.audition_kit(&kit, pad),
            Command::PluginShow { target } => {
                self.audition(AbSide::B)?;
                self.show_plugin(&target)
            }
            Command::ClickOn | Command::ClickOff => {
                self.engine.click(matches!(command, Command::ClickOn));
                Ok(json!({"command":command.spec().name}))
            }
            Command::CountInOn | Command::CountInOff => {
                self.engine.count_in(matches!(command, Command::CountInOn));
                Ok(json!({"command":command.spec().name}))
            }
            Command::Record => self.record(),
            Command::Play => self.transport("play", TransportCommand::Play),
            Command::Stop => self.transport("stop", TransportCommand::Stop),
            Command::Seek { beat } => self.transport("seek", TransportCommand::Seek(beat)),
            Command::Undo | Command::Redo => {
                self.history(matches!(command, Command::Redo), assignments)
            }
            Command::Save { file } => {
                let file = self.path(file)?;
                let mut project = self.document.project().clone();
                let captures = self.engine.capture_plugins(&project, |_, _, _| true)?;
                apply_captures(&mut project, &captures);
                let copied = media::save_with_audio(&project, self.project_path.as_deref(), &file)?;
                self.preserve_captures(&captures);
                self.engine.acknowledge_plugins(&captures);
                self.saved_revision = Some(self.document.revision());
                self.project_path = Some(file);
                Ok(json!({"command":"save", "copied": copied}))
            }
            Command::Open {
                file,
                discard,
                no_midi,
                ..
            } => self.open(file, discard, no_midi),
            Command::Quit { force } => {
                self.finish_recording()?;
                self.guard(force, "--force")?;
                self.close_ab(false);
                self.quit = true;
                Ok(json!({"command":"quit"}))
            }
            edit if edit.spec().kind == Kind::Edit => {
                self.audition(AbSide::B)?;
                self.execute_project_edit(edit, gesture, assignments)
            }
            other => Err(RequestError::new(
                "invalid_command",
                format!("cannot execute {} on the document.", other.spec().name),
                "Pass an edit or session command.",
            )),
        }
    }

    fn execute_live_batch(
        &mut self,
        commands: Vec<(usize, Command)>,
        gesture: Option<GestureId>,
        assignments: &mut Assignments,
    ) -> Result<Value, RequestError> {
        for (line, command) in &commands {
            self.guard_recording_edit(command)
                .map_err(|error| error.at_line(*line, command.spec().name))?;
        }
        if !commands.is_empty() {
            self.audition(AbSide::B)?;
        }
        let retry = (self.engine.recording()
            && commands
                .iter()
                .any(|(_, command)| matches!(command, Command::TrackRemove { .. })))
        .then(|| commands.clone());
        let result = self.stage_live_batch(commands, gesture, assignments);
        if let Some(commands) = retry
            && result
                .as_ref()
                .is_err_and(|error| error.code() == "finish_recording")
        {
            // Only a valid staged removal of the armed identity should end the take.
            if let Some((line, command)) = commands
                .iter()
                .find(|(_, command)| matches!(command, Command::TrackPlugin { .. }))
            {
                return Err(CommandError::new(
                    "recording_active",
                    "cannot assign a CLAP instrument in a batch that removes the recording track.",
                    "End the take before running the batch.",
                )
                .at_line(*line, command.spec().name)
                .into());
            }
            self.finish_recording()?;
            // The finished take is a separate undo step, so stage from it again.
            return Ok(json!(self.stage_live_batch(
                commands,
                gesture,
                assignments
            )?));
        }
        Ok(json!(result?))
    }

    fn stage_live_batch(
        &mut self,
        commands: Vec<(usize, Command)>,
        gesture: Option<GestureId>,
        assignments: &mut Assignments,
    ) -> Result<Outcome, CommandError> {
        let recorded_key = self
            .engine
            .armed()
            .filter(|_| self.engine.recording())
            .and_then(|id| self.document.project().track(id).ok())
            .map(Track::key);
        let mut captures: Vec<PluginCapture> = Vec::new();
        let folder = self.project_path.as_deref().and_then(Path::parent);
        let engine = &mut self.engine;
        let result = execute_batch_with(
            &mut self.document,
            commands,
            folder,
            gesture,
            |mut phase| {
                match &mut phase {
                    EditPhase::Command(project, command) => {
                        // Resolve IDs in staged order, but never overwrite a staged
                        // plugin edit with another snapshot of its unchanged live instance.
                        let captured = engine.capture_plugins(project, |owner, id, sound| {
                            captures_before(command, owner, id, sound) && {
                                let key = project.clap_key(id);
                                !captures.iter().any(|capture| capture.key == key)
                            }
                        })?;
                        apply_captures(project, &captured);
                        captures.extend(captured);
                    }
                    EditPhase::Commit { after, .. }
                        if recorded_key.is_some_and(|key| after.track_by_key(key).is_none()) =>
                    {
                        return Err(CommandError::new(
                            "finish_recording",
                            "The batch removes the recording track.",
                            "End the take before removing its track.",
                        ));
                    }
                    EditPhase::Commit { .. } => {}
                }
                prepare_live_sound(engine, assignments, phase)
            },
        );
        self.preserve_captures(&captures);
        result
    }

    fn execute_project_edit(
        &mut self,
        edit: Command,
        gesture: Option<GestureId>,
        assignments: &mut Assignments,
    ) -> Result<Value, RequestError> {
        if self.removes_armed(&edit) {
            self.finish_recording()?;
        }
        let captures = self
            .engine
            .capture_plugins(self.document.project(), |owner, id, sound| {
                captures_before(&edit, owner, id, sound)
            })?;
        self.preserve_captures(&captures);
        let direct = captures.first().filter(|capture| {
            matches!(edit, Command::PluginParamSet { .. }) && capture.state.bytes.is_some()
        });
        let mut applied = None;
        let folder = self.project_path.as_deref().and_then(Path::parent);
        Ok(json!(execute_edit_with(
            &mut self.document,
            edit,
            folder,
            gesture,
            |phase| match (direct, phase) {
                (Some(capture), EditPhase::Command(project, command)) => {
                    applied = prepare_live_param(&mut self.engine, project, command, capture)?;
                    Ok(())
                }
                (Some(capture), EditPhase::Commit { after, .. })
                    if let Some(generation) = applied =>
                {
                    self.engine.record_applied_state(
                        capture,
                        after
                            .clap_sound_for_key(&capture.key)
                            .expect("a parameter edit keeps its CLAP assignment"),
                        generation,
                    );
                    Ok(())
                }
                (_, phase) => prepare_live_sound(&mut self.engine, assignments, phase),
            },
        )?))
    }

    fn plugin_info(&mut self, id: &str) -> Result<Value, RequestError> {
        let target = query::plugin_target::Target::resolve(
            audition_project(&self.document, self.ab.as_ref()),
            id,
        )?;
        target.info(self.engine.rate(), |sound| {
            self.engine.plugin_latency(id, sound)
        })
    }

    fn show_plugin(&mut self, id: &str) -> Result<Value, RequestError> {
        use ff_clap::EditorError;

        use query::plugin_target::Target;

        let project = audition_project(&self.document, self.ab.as_ref());
        let target = Target::resolve(project, id)?;
        let sound = target.sound();
        self.engine.reclaim();
        if sound.is_some()
            && self.engine.hosts_plugins()
            && !self.engine.wait_for_plugin_assignments()
        {
            return Err(RequestError::new(
                "clap_editor_no_live_instance",
                format!("{id}: CLAP assignment update timed out."),
                "Check the live audio output and retry.",
            ));
        }
        if sound.is_some()
            && let Some(error) = self.engine.plugin_error(id)
        {
            return Err(error.into());
        }
        sound
            .and_then(|sound| {
                self.engine
                    .plugin_state_handle(&project.clap_key(id), sound)
            })
            .ok_or(EditorError::NoLiveInstance)
            .and_then(|handle| handle.show_editor_with_transport(self.editor_transport.clone()))
            .map_err(|error| {
                let (code, hint) = match error {
                    EditorError::NoLiveInstance => (
                        "clap_editor_no_live_instance",
                        "Use an active CLAP instrument or effect in a session with audio output.",
                    ),
                    EditorError::Unsupported => (
                        "clap_editor_unsupported",
                        "Use a plugin that supports embedded X11.",
                    ),
                    EditorError::Display(_) => (
                        "clap_editor_display",
                        "Start the session with access to an X11 or XWayland display (DISPLAY).",
                    ),
                    _ => (
                        "clap_editor",
                        "Check the plugin and try opening its editor again.",
                    ),
                };
                RequestError::new(code, format!("{id}: {error}"), hint)
            })?;
        Ok(match target {
            Target::Track(_) => json!({"command":"plugin show", "track":id}),
            Target::Effect { .. } => json!({"command":"plugin show", "target":id}),
        })
    }

    fn history(
        &mut self,
        redo: bool,
        assignments: &mut Assignments,
    ) -> Result<Value, RequestError> {
        self.audition(AbSide::B)?;
        self.finish_recording()?;
        if self.engine.hosts_plugins()
            && let Some(target) = self.document.history_target(redo)
        {
            let captures =
                self.engine
                    .capture_plugins(self.document.project(), |_, id, sound| {
                        !target
                            .clap_sound_for_key(&self.document.project().clap_key(id))
                            .is_some_and(|next| sound.same_revision(next))
                    })?;
            self.preserve_captures(&captures);
            let target = self
                .document
                .history_target(redo)
                .expect("capturing sounds does not alter history depth");
            prepare_snapshot(
                &mut self.engine,
                self.document.project(),
                target,
                assignments,
                false,
            )?;
        }
        Ok(json!(if redo {
            self.document.redo()?
        } else {
            self.document.undo()?
        }))
    }

    fn audition_patch(
        &mut self,
        patch: &str,
        pitch: Option<Pitch>,
        velocity: Option<u8>,
        length: Option<Ticks>,
        track: Option<&str>,
    ) -> Result<Value, RequestError> {
        let project = audition_project(&self.document, self.ab.as_ref());
        let library = patch.starts_with(LIBRARY_PREFIX).then(Library::read);
        let sound = library
            .as_ref()
            .map(|library| library.sound(patch))
            .transpose()?;
        let is_kit = sound.map_or_else(
            || {
                project
                    .resolve_sound(patch)
                    .is_ok_and(|entry| entry.kind() == CatalogKind::Kit)
            },
            |sound| sound.entry().kind() == CatalogKind::Kit,
        );
        if is_kit {
            if velocity.is_some() || length.is_some() || track.is_some() {
                return Err(RequestError::new(
                    "invalid_command",
                    "--vel, --length and --track are patch-only options.",
                    "Omit them to hear the kit, or pass --pitch to hear one pad.",
                ));
            }
            if let Some(sound) = sound {
                self.engine
                    .audition_kit_from(&sound.project, sound.entry().id.name, pitch)?;
            } else {
                self.engine.audition_kit(patch, pitch)?;
            }
            return Ok(json!({"command":"patch audition", "patch":patch, "pad":pitch}));
        }
        let note = if let Some(sound) = sound {
            let entry = sound.entry();
            let graph = entry.patch().expect("non-kit entry is a patch");
            let note = entry
                .preview
                .note(pitch, velocity, length)
                .expect("patch previews use a note");
            self.engine.audition_external(graph, note, track)?;
            note
        } else {
            self.engine
                .audition(patch, pitch, velocity, length, track)?
        };
        Ok(json!({
            "command": "patch audition", "patch": patch, "pitch": note.pitch,
            "vel": note.velocity, "length": note.length,
        }))
    }

    fn audition_kit(&mut self, kit: &str, pad: Option<Pitch>) -> Result<Value, RequestError> {
        if kit.starts_with(LIBRARY_PREFIX) {
            let library = Library::read();
            let sound = library.sound(kit)?;
            self.engine
                .audition_kit_from(&sound.project, sound.entry().id.name, pad)?;
        } else {
            self.engine.audition_kit(kit, pad)?;
        }
        Ok(json!({"command":"kit audition", "kit":kit, "pad":pad}))
    }

    fn open(
        &mut self,
        file: Option<String>,
        discard: bool,
        no_midi: bool,
    ) -> Result<Value, RequestError> {
        self.finish_recording()?;
        self.guard(discard, "--discard")?;
        let file = self.path(file)?;
        self.document = Document::new(load(&file)?);
        self.ab = None;
        self.load_generation += 1;
        if no_midi {
            self.midi = None;
        }
        self.saved_revision = Some(0);
        self.project_path = Some(file);
        if let Some(eq_tap) = &self.eq_tap {
            eq_tap.clear();
        }
        Ok(json!({"command":"open"}))
    }

    fn hum_lost(&mut self, change: HumBindingChange) {
        self.hum.lose(&mut self.engine, HumReason::Binding(change));
    }

    fn record(&mut self) -> Result<Value, RequestError> {
        self.audition(AbSide::B)?;
        if self.engine.armed().is_none() {
            return Err(RequestError::new(
                "no_record_track",
                "there is no track to record on. Add one with fast-forward track add.",
                "Add one with fast-forward track add.",
            ));
        }
        if !self.engine.record() {
            return Err(audio_timeout());
        }
        self.await_audio()?;
        Ok(self.playback_reply("record"))
    }

    fn toggle_editor_transport(&mut self, published: &RwLock<Snapshot>, callbacks: &[Callback]) {
        let command = if self.engine.status().playing {
            Command::Stop
        } else {
            Command::Play
        };
        self.handle_request(command.into(), RequestMode::Current, published, callbacks);
    }

    fn transport(&mut self, name: &str, command: TransportCommand) -> Result<Value, RequestError> {
        self.engine.transport(command);
        self.await_audio()?;
        Ok(if name == "play" {
            self.playback_reply(name)
        } else {
            json!({"command":name})
        })
    }

    fn playback_reply(&self, name: &str) -> Value {
        let project = audition_project(&self.document, self.ab.as_ref());
        let detectors: Vec<_> = project
            .tracks()
            .iter()
            .filter(|track| project.audible(track))
            .flat_map(|track| track.inserts())
            .filter(|insert| !insert.bypassed())
            .filter_map(|insert| match insert.effect() {
                InsertEffect::Compressor {
                    detector: DetectorSource::Track(id),
                    ..
                } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let mut warnings: Vec<_> = project.tracks().iter()
            .filter(|track| project.audible(track) || detectors.contains(&track.id()))
            .filter_map(|track| {
                let clap_id = track.clap_id()?;
                if self.engine.hosts_plugins() {
                    self.engine.plugin_error(track.id()).map(|error| error.message().to_owned())
                } else {
                    Some(format!("{}: live playback unavailable for CLAP {clap_id:?}; use render or measure.", track.id()))
                }
            }).collect();
        warnings.extend(
            project
                .tracks()
                .iter()
                .filter(|track| project.audible(track))
                .flat_map(|track| track.inserts())
                .filter(|insert| !insert.bypassed())
                .filter_map(|insert| self.engine.plugin_error(insert.id()))
                .map(|error| error.message().to_owned()),
        );
        let mut reply = json!({"command":name});
        if !warnings.is_empty() {
            reply["warnings"] = json!(warnings);
        }
        reply
    }

    fn guard_recording_edit(&self, command: &Command) -> Result<(), CommandError> {
        if matches!(command, Command::NoteQuantize { .. }) && self.engine.recording() {
            return Err(CommandError::new(
                "recording_active",
                "cannot quantize notes while recording.",
                "End the take before quantizing.",
            ));
        }
        Ok(())
    }

    fn removes_armed(&self, command: &Command) -> bool {
        matches!(command, Command::TrackRemove { track } if self.engine.armed() == Some(track))
    }

    fn finish_recording(&mut self) -> Result<(), RequestError> {
        if self.engine.recording() {
            self.engine.finish_recording();
            self.await_audio()?;
        }
        Ok(())
    }

    fn await_audio(&mut self) -> Result<(), RequestError> {
        if !self
            .engine
            .wait_for_transport(|| self.output.flush_simulated_controls())
        {
            return Err(audio_timeout());
        }
        self.engine.commit_recording(&mut self.document)?;
        Ok(())
    }

    fn path(&self, file: Option<String>) -> Result<PathBuf, RequestError> {
        let file = file
            .map(PathBuf::from)
            .or_else(|| self.project_path.clone())
            .ok_or_else(|| {
                RequestError::new(
                    "no_project_path",
                    "no project path. Pass a path.",
                    "Pass a project filename.",
                )
            })?;
        Ok(std::path::absolute(file).map_err(anyhow::Error::from)?)
    }

    fn guard(&self, discard: bool, switch: &str) -> Result<(), RequestError> {
        if self.dirty() && !discard {
            let (message, hint) = if self.ab.is_some() {
                (
                    format!("an A/B comparison is open. Resolve it first or use {switch}."),
                    RESOLVE_HINT,
                )
            } else {
                (
                    format!("unsaved changes. Save first or use {switch}."),
                    "Use fast-forward save to keep your changes.",
                )
            };
            return Err(RequestError::new("unsaved_changes", message, hint));
        }
        Ok(())
    }
}

fn prepare_snapshot(
    engine: &mut EngineInput,
    project: &Project,
    target: &Project,
    assignments: &mut Assignments,
    restore: bool,
) -> Result<(), CommandError> {
    let playing = engine.status().playing;
    for track in target.tracks() {
        let current = project.track_by_key(track.key());
        let Some(id) = track
            .clap_id()
            .filter(|_| !current.is_some_and(|old| track.same_clap_assignment(old)))
        else {
            continue;
        };
        // Like open, history can restore a silent, unavailable track. Refuse only
        // if it would displace a working assignment during playback.
        if let Err(error) =
            engine.prepare_assignment(track, id, track.clap_state().cloned(), assignments)
            && playing
            && current.is_some_and(|track| !engine.assignment_failed(track))
        {
            return Err(error);
        }
    }
    engine.load_live_revisions(project, target, restore)
}

fn prepare_live_sound(
    engine: &mut EngineInput,
    assignments: &mut Assignments,
    phase: EditPhase<'_>,
) -> Result<(), CommandError> {
    let (project, command) = match phase {
        EditPhase::Command(project, command) => (project, command),
        EditPhase::Commit { before, after } => {
            return engine.prepare_revisions(before, after, assignments);
        }
    };
    sound_library::prepare(project, command, |project, id, sound| {
        let key = project.clap_key(id);
        if let ff_core::ClapTargetKey::Instrument(track) = key
            && let Some((plugin, hosted)) = assignments.get(&track)
            && sound.clap_id() == plugin
        {
            return Some(hosted.state_handle());
        }
        engine.plugin_state_handle(&key, sound).cloned()
    })?;
    if let Command::TrackPlugin { track, plugin } = command {
        let track = project.note_track(track)?;
        if track.clap_id() != Some(plugin) {
            engine.prepare_assignment(track, plugin, None, assignments)?;
        }
    }
    Ok(())
}

fn prepare_live_param(
    engine: &mut EngineInput,
    project: &Project,
    command: &mut Command,
    capture: &PluginCapture,
) -> Result<Option<u64>, CommandError> {
    let Command::PluginParamSet {
        target,
        param,
        value,
        text,
        state,
    } = command
    else {
        unreachable!("only a single parameter set is applied to the live instance");
    };
    let target = query::plugin_target::Target::resolve(project, target)?;
    let sound = target.require_sound()?;
    let plugin = sound.clap_id();
    let edit = sound_library::param_edit(param, value, *text)?;
    let result = capture
        .instance
        .edit_param(edit)
        .map_err(|error| sound_library::param_edit_error(&target, plugin, param, error))?;
    match result {
        ff_clap::LiveEdit::Applied { param, previous } => {
            let (bytes, generation) = engine.capture_edited_param(capture)?;
            *state = Some(sound_library::param_result(
                &target, plugin, bytes, &param, &previous,
            ));
            Ok(Some(generation))
        }
        ff_clap::LiveEdit::Fallback { id, value } => {
            let edit = ff_clap::Edit::Param {
                id,
                value: ff_clap::ParamValue::Plain(value),
            };
            match sound_library::prepare_param_state(&target, sound, param, edit) {
                Ok(prepared) => {
                    *state = Some(prepared);
                    Ok(None)
                }
                Err(error) => {
                    // A timed-out edit could still be queued when headless preparation fails.
                    engine.restore_param_capture(capture)?;
                    Err(error)
                }
            }
        }
    }
}

fn captures_before(command: &Command, owner: &str, id: &str, sound: &ClapSound) -> bool {
    match command {
        Command::TrackRemove { track } => track == owner,
        Command::InsertRemove { track, insert } => track == owner && insert == id,
        Command::TrackPatch { track: target, .. }
        | Command::PluginPresetLoad { target, .. }
        | Command::PluginParamSet { target, .. } => target == id,
        Command::TrackPlugin { track, plugin } => track == id && sound.clap_id() != plugin,
        Command::ReturnRemove { ret } => ret == owner,
        Command::ReturnEffectRemove { ret, block } => ret == owner && block == id,
        Command::MasterEffectRemove { block } => owner == "master" && block == id,
        _ => false,
    }
}

fn apply_captures(project: &mut Project, captures: &[PluginCapture]) {
    for capture in captures {
        if let Some(bytes) = &capture.state.bytes {
            project.capture_clap_target(&capture.key, &capture.sound, bytes);
        }
    }
}

fn changes_input_status(request: &Request) -> bool {
    matches!(
        request,
        Request::Command(Command::InputSelect { .. } | Command::InputOff)
    )
}

fn changes_live_status(request: &Request) -> bool {
    matches!(
        request,
        Request::Command(
            Command::Play
                | Command::Stop
                | Command::Seek { .. }
                | Command::TrackArm { .. }
                | Command::Record
                | Command::ClickOn
                | Command::ClickOff
                | Command::CountInOn
                | Command::CountInOff
                | Command::AudioBuffer { .. }
                | Command::HumEnable
                | Command::HumDisable
                | Command::MidiConnect { .. }
                | Command::MidiRescan
        )
    )
}

fn audio_timeout() -> RequestError {
    RequestError::new(
        "audio_timeout",
        "the audio clock did not acknowledge the command yet.",
        "Check fast-forward status or restart with fast-forward serve --no-audio.",
    )
}

pub(crate) fn load(path: &Path) -> Result<Project> {
    Project::load(path).with_context(|| format!("could not load {}", path.display()))
}

fn meter_ids(project: &Project) -> impl Iterator<Item = &str> {
    project
        .tracks()
        .iter()
        .map(|track| track.id())
        .chain(project.returns().iter().map(|ret| ret.id()))
        .take(METER_SLOTS)
}

fn silent_meters(project: &Project) -> MeterReading {
    let silent = |id: &str| StripLevel {
        id: id.to_owned(),
        left: 0.0,
        right: 0.0,
        chain_input: [0.0; 2],
        stages: Vec::new(),
    };
    MeterReading {
        strips: meter_ids(project).map(silent).collect(),
        master: silent("master"),
        reduction_db: 0.0,
    }
}

fn project_changed() -> RequestError {
    RequestError::new(
        "project_changed",
        "the project changed before the edit could be applied.",
        "Read the current project and retry.",
    )
}

impl SessionHandle {
    /// Executes edits on the owner thread and queries on the calling thread.
    pub fn execute(&self, request: Request) -> Reply {
        self.execute_request(request, None)
    }

    /// Executes an in-process edit or edit batch as part of a gesture, never over IPC.
    pub fn execute_gesture(&self, request: Request, gesture: GestureId) -> Reply {
        self.execute_gesture_mode(request, RequestMode::Gesture(gesture, None))
    }

    // A delayed knob edit must not land on a reloaded or replaced instrument.
    // Return the committed sound so the next target can check its revision too.
    pub(crate) fn execute_sound_gesture(
        &self,
        request: Request,
        gesture: GestureId,
        track: TrackKey,
        sound: ClapSound,
    ) -> (Reply, Option<ClapSound>) {
        let (applied, receive) = mpsc::sync_channel(1);
        let guard = SoundGuard {
            track,
            sound,
            applied,
        };
        let reply = self.execute_gesture_mode(
            request,
            RequestMode::Gesture(gesture, Some(Box::new(guard))),
        );
        (reply, receive.try_recv().ok())
    }

    fn execute_gesture_mode(&self, request: Request, mode: RequestMode) -> Reply {
        let edit_only = match &request {
            Request::Command(command) => command.spec().kind == Kind::Edit,
            Request::Batch(commands) => commands
                .iter()
                .all(|(_, cmd)| cmd.spec().kind == Kind::Edit),
        };
        if !edit_only {
            return Reply {
                result: Err(RequestError::new(
                    "gesture_edit_only",
                    "gestures can only contain edit commands.",
                    "Use execute for commands that are not edits.",
                )),
                revision: self.view().status.revision,
                soloed: None,
                limiter: None,
            };
        }
        self.execute_on_owner(request, mode)
    }

    /// Executes a request only if the project observed by the caller is still loaded.
    pub fn execute_in_generation(&self, request: Request, generation: u64) -> Reply {
        self.execute_request(request, Some(generation))
    }

    fn execute_request(&self, request: Request, generation: Option<u64>) -> Reply {
        if let Request::Command(command) = &request {
            if generation.is_none() && matches!(command, Command::Status) {
                let status = self.status();
                return Reply {
                    revision: status.revision,
                    soloed: None,
                    limiter: None,
                    result: serde_json::to_value(status)
                        .map_err(|error| RequestError::from(anyhow::Error::from(error))),
                };
            }
            if generation.is_none() && matches!(command, Command::Meters) {
                return Reply {
                    revision: self.view().status.revision,
                    soloed: None,
                    limiter: None,
                    result: Ok(query::meters(&self.meters())),
                };
            }
            if matches!(
                command,
                Command::Render { .. }
                    | Command::Listen { .. }
                    | Command::Measure { .. }
                    | Command::Spectrum { .. }
                    | Command::Clash { .. }
                    | Command::Overview { .. }
            ) {
                return self.sound_query(command, generation);
            }
            if query::handles(command) {
                let view = self.view();
                let result = if generation.is_some_and(|expected| expected != view.load_generation)
                {
                    Err(project_changed().into())
                } else if let Command::ClipList { track } = command {
                    query::clip_list(&view.project, track.as_deref(), |file| {
                        view.status
                            .missing_audio
                            .binary_search_by(|item| item.as_str().cmp(file))
                            .is_ok()
                    })
                } else {
                    query::execute(
                        &view.project,
                        view.status.project_path.as_deref(),
                        view.status.revision,
                        command,
                    )
                };
                return Reply {
                    revision: view.status.revision,
                    soloed: None,
                    limiter: None,
                    result: result.map_err(RequestError::from),
                };
            }
        }
        self.execute_on_owner(
            request,
            generation.map_or(RequestMode::Current, RequestMode::Generation),
        )
    }

    fn sound_query(&self, command: &Command, generation: Option<u64>) -> Reply {
        if let Command::Listen { out, .. } = command
            && let Some((seconds, cue)) = command.listen_history()
        {
            let (send, receive) = mpsc::sync_channel(0);
            let result = command
                .validate()
                .map_err(RequestError::from)
                .and_then(|()| {
                    self.send
                        .send(Message::History {
                            seconds,
                            cue: cue.map(str::to_owned),
                            generation,
                            reply: send,
                        })
                        .map_err(|_closed| session_closed())?;
                    receive.recv().map_err(|_closed| session_closed())?
                });
            let (revision, result) = match result {
                Ok(HistoryReply {
                    status,
                    window,
                    cue,
                }) => (
                    status.revision,
                    query::listen::captured(&window, &status, seconds, out.as_deref(), cue)
                        .map_err(RequestError::from),
                ),
                Err(error) => (self.view().status.revision, Err(error)),
            };
            return Reply {
                revision,
                result,
                soloed: None,
                limiter: None,
            };
        }
        let (send, receive) = mpsc::sync_channel(0);
        let snapshot = self
            .send
            .send(Message::SoundSnapshot(generation, send))
            .map_err(|_closed| session_closed())
            .and_then(|()| receive.recv().map_err(|_closed| session_closed()))
            .and_then(std::convert::identity);
        let (revision, result) = match snapshot {
            Ok(view) => {
                let path = view.status.project_path.as_deref();
                let result = if matches!(command, Command::Listen { .. }) {
                    query::listen::read(&view.project, path, command, Some(&view.status))
                } else {
                    query::execute(&view.project, path, view.status.revision, command)
                };
                (view.status.revision, result.map_err(RequestError::from))
            }
            Err(error) => (self.view().status.revision, Err(error)),
        };
        Reply {
            revision,
            result,
            soloed: None,
            limiter: None,
        }
    }

    fn execute_on_owner(&self, request: Request, mode: RequestMode) -> Reply {
        let (send, receive) = mpsc::sync_channel(1);
        if self
            .send
            .send(Message::Execute(request, mode, send))
            .is_ok()
            && let Ok(reply) = receive.recv()
        {
            return reply;
        }
        Reply {
            result: Err(session_closed()),
            revision: self.view().status.revision,
            soloed: None,
            limiter: None,
        }
    }

    /// Returns a stable view of the current project.
    pub fn snapshot(&self) -> Arc<Project> {
        self.view().project
    }

    /// Returns a project snapshot and its load generation from the same publication.
    /// The generation changes on every successful `open`, including reloading the same file.
    pub fn snapshot_with_generation(&self) -> (Arc<Project>, u64) {
        let view = self.view();
        (view.project, view.load_generation)
    }

    /// Reads the project, load generation, and last published status without waiting for the owner.
    /// Unlike [`Self::status`], the transport position is not sampled again.
    pub fn snapshot_with_status(&self) -> (Arc<Project>, u64, Status) {
        let view = self.view();
        (view.project, view.load_generation, view.status)
    }

    /// Reads the published waveform for a project-relative file without asking the owner thread.
    pub fn peaks(&self, file: &str) -> Option<Arc<media::Peaks>> {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .waveforms
            .get(file)
            .cloned()
    }

    /// Reads the most recent buffer peaks, or silent levels in a `--no-audio` session.
    pub fn meters(&self) -> MeterReading {
        self.meters
            .as_ref()
            .map_or_else(|| silent_meters(&self.snapshot()), |bank| bank.read())
    }

    /// Reads peaks into a reusable frame, clearing levels in a `--no-audio` session.
    ///
    /// # Panics
    /// Panics if the session thread poisoned the project snapshot lock.
    pub fn meters_into(&self, frame: &mut MeterFrame) {
        if let Some(bank) = &self.meters {
            bank.read_into(frame);
        } else {
            let view = self
                .snapshot
                .read()
                .expect("snapshot writer holds no user code");
            frame.set_levels(
                meter_ids(&view.project).map(|id| (id, [0.0; 2])),
                [0.0; 2],
                0.0,
            );
        }
    }

    /// Selects one track EQ insert `(track_id, insert_id)` for live post-EQ spectrum tapping,
    /// or clears the watch when `None`. No-op in a `--no-audio` session.
    pub fn watch_eq(&self, target: Option<(&str, &str)>) {
        if let Some(tap) = &self.eq_tap {
            tap.set_target(target);
        }
    }

    /// Returns the currently watched `(track_id, insert_id)` EQ insert, if any.
    pub fn watched_eq(&self) -> Option<(String, String)> {
        self.eq_tap.as_deref().and_then(EqSpectrumTap::target)
    }

    /// Computes live 31-band post-EQ spectrum levels for the watched EQ using a reusable analyzer.
    /// Returns `None` in `--no-audio`, when unwatched, or before samples arrive for the watch.
    pub fn live_eq_spectrum_into(&self, analyzer: &mut LiveSpectrum) -> Option<SpectrumReading> {
        analyzer.read(self.eq_tap.as_deref()?)
    }

    /// One-shot convenience read of live 31-band post-EQ spectrum levels for the watched EQ.
    /// Prefer [`Self::live_eq_spectrum_into`] when polling repeatedly.
    pub fn live_eq_spectrum(&self) -> Option<SpectrumReading> {
        self.eq_tap
            .as_deref()
            .and_then(EqSpectrumTap::read_spectrum)
    }

    /// Subscribes to the explicitly assigned mono input of one project track.
    /// This control call does not open an input device.
    ///
    /// # Errors
    /// Fails if the track is missing, a reader is already attached, or the session stopped.
    pub fn attach_input(&self, track: &str) -> Result<InputReader, RequestError> {
        let (send, receive) = mpsc::sync_channel(1);
        self.send
            .send(Message::AttachInput(track.into(), send))
            .map_err(|_disconnected| session_closed())?;
        receive.recv().map_err(|_disconnected| session_closed())?
    }

    /// Attaches a virtual MIDI source, independent of the hardware ports.
    /// Returns `None` if the session has ended. Dropping it releases its keys.
    pub fn midi_router(&self) -> Option<MidiRouter> {
        let (send, receive) = mpsc::sync_channel(1);
        self.send.send(Message::AttachMidi(send)).ok()?;
        receive.recv().ok()
    }

    /// Returns the current project's status.
    pub fn status(&self) -> Status {
        let (send, receive) = mpsc::sync_channel(1);
        if self.send.send(Message::Status(send)).is_ok()
            && let Ok(status) = receive.recv()
        {
            return status;
        }
        let mut status = self.view().status;
        status.controller = self.controller_status();
        status
    }

    pub(crate) fn controller_status(&self) -> ControllerStatus {
        self.controller
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn set_controller(&self, status: ControllerStatus) {
        *self
            .controller
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    /// Tell the session owner to quit and notify subscribers, discarding unsaved work.
    /// Process shutdown must not wait for a save prompt or a failing audio device.
    pub fn request_shutdown(&self) {
        let _sent = self.send.send(Message::Shutdown);
    }

    /// Quit the session for all handles, discarding unsaved work, and wait for audio teardown.
    /// This can block on an audio device or plugin. Do not call it from a session callback.
    pub fn shutdown_and_wait(self) {
        self.request_shutdown();
        let mut owner = self
            .owner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(thread) = owner.take() {
            drop(thread.join());
        }
    }

    /// Whether the session has begun quitting.
    pub fn is_quitting(&self) -> bool {
        self.view().quitting
    }

    /// Registers a callback for project revisions, status changes, and when stopped meters wake.
    /// The callback runs on the owner thread and must not execute commands, read `status`,
    /// attach input or MIDI, call `shutdown_and_wait`, or panic.
    pub fn subscribe(&self, callback: impl Fn(&Status) + Send + 'static) {
        let _sent = self.send.send(Message::Subscribe(Box::new(callback)));
    }

    pub(crate) fn view(&self) -> Snapshot {
        self.snapshot
            .read()
            .expect("snapshot writer holds no user code")
            .clone()
    }
}

fn session_closed() -> RequestError {
    RequestError::new(
        "session_closed",
        "the session has ended.",
        "Start a session with fast-forward serve.",
    )
}

#[cfg(test)]
#[path = "../tests/support/plugin.rs"]
mod plugin_fixture;

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::atomic::Ordering,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    };

    use super::{
        AudioOptions, AudioOutput, Command, Request, Session, SessionHandle, Value, cpal_input,
    };
    use crate::live::LiveEngine;

    fn metered_session(path: Option<PathBuf>) -> SessionHandle {
        Session::start_with_input(path, false, cpal_input())
            .expect("start session on the silent clock with live meters enabled")
    }

    #[test]
    fn no_audio_audition_does_not_wake_meter_observers() {
        let mut driven = None;
        let session = Session::start_with_audio(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
            || ff_core::Project::new("Untitled"),
            cpal_input(),
            false,
            |project, options, meters, eq_tap, _| {
                // Advance audition audio by hand instead of racing the silent clock.
                let (live, input) =
                    LiveEngine::new(project, ff_dsp::SAMPLE_RATE, Arc::clone(&meters));
                let live = live.with_eq_tap(eq_tap);
                driven = Some((live, meters));
                let (output, _) = AudioOutput::open(project, options)?;
                Ok((output, input))
            },
        )
        .unwrap();
        let (wake, wakes) = mpsc::channel();
        session.subscribe(move |_| {
            let _sent = wake.send(());
        });
        let audition = Command::parse_text("patch audition", &["factory:init"]).unwrap();
        session.execute(audition.into()).result.unwrap();
        let (mut live, meters) = driven.unwrap();
        live.process(&mut [0.0; 512]);
        assert!(meters.active());
        // Two round trips ensure the owner polls meter activity after processing the buffer.
        session.status();
        session.status();
        assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Empty));
    }

    #[test]
    fn stopped_audition_wakes_meter_observers() {
        let session = metered_session(None);
        for (name, args) in [
            ("patch new", &["direct"][..]),
            ("cable add", &["direct", "note.vel", "out.in"]),
        ] {
            session
                .execute(Command::parse_text(name, args).unwrap().into())
                .result
                .unwrap();
        }
        let (wake, wakes) = mpsc::channel();
        session.subscribe(move |status| {
            let _sent = wake.send(status.transport.playing);
        });
        assert_eq!(
            wakes.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );

        session
            .execute(
                Command::parse_text("patch audition", &["direct"])
                    .unwrap()
                    .into(),
            )
            .result
            .unwrap();
        assert_eq!(wakes.recv_timeout(Duration::from_secs(1)), Ok(false));
        assert_eq!(
            wakes.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
    }

    #[test]
    fn playing_session_exposes_current_peaks_and_limiter_reduction() {
        let session = metered_session(None);
        for (name, args) in [
            ("patch new", &["direct"][..]),
            ("cable add", &["direct", "note.vel", "out.in"]),
            ("track add", &["lead", "--patch", "direct"]),
            ("track add", &["silent"]),
            ("track volume", &["t1", "6"]),
            ("note add", &["t1", "C4", "0", "8", "--vel", "127"]),
            ("note add", &["t1", "E4", "0", "8", "--vel", "127"]),
            ("note add", &["t1", "G4", "0", "8", "--vel", "127"]),
            ("play", &[]),
        ] {
            session
                .execute(Request::Command(Command::parse_text(name, args).unwrap()))
                .result
                .unwrap();
        }
        let reading = session.meters();
        assert!(reading.strips[0].left > 1.0);
        assert_eq!(reading.strips[1].left.to_bits(), 0);
        assert!(reading.reduction_db < 0.0);
        let mut frame = ff_dsp::MeterFrame::default();
        session.meters_into(&mut frame);
        assert!(frame.level("t1")[0] > 1.0);
        assert_eq!(frame.level("t2").map(f32::to_bits), [0; 2]);
        assert!(frame.level("master")[0] > 0.0);
        assert!(frame.visible_reduction().is_some());
        let json = session
            .execute(Request::Command(Command::Meters))
            .result
            .unwrap();
        assert_eq!(json["strips"][1]["peak_dbfs"], Value::Null);
        let peak_dbfs = json["master"]["peak_dbfs"].as_f64().unwrap();
        assert!((-6.0..=-1.0).contains(&peak_dbfs));
        assert!(json["master"]["reduction_db"].as_f64().unwrap() < 0.0);
    }

    fn clap_session(path: Option<PathBuf>) -> SessionHandle {
        Session::start_with_audio(
            path,
            AudioOptions::default(),
            true,
            || ff_core::Project::new("CLAP assignment"),
            cpal_input(),
            true,
            |project, options, meters, eq_tap, path| {
                let (engine, input) =
                    LiveEngine::new_with_audio(project, ff_dsp::SAMPLE_RATE, meters, path);
                let engine = engine.with_eq_tap(eq_tap);
                Ok((
                    AudioOutput::silent(engine, options.buffer, "test clock")?,
                    input,
                ))
            },
        )
        .expect("start a device-free CLAP session")
    }

    #[test]
    fn failed_live_clap_preparation_keeps_assignment_and_batch_atomic() {
        if !super::plugin_fixture::in_fixture(
            "session::tests::failed_live_clap_preparation_keeps_assignment_and_batch_atomic",
        ) {
            return;
        }
        let session = clap_session(None);
        let run = |name, args: &[&str]| {
            session
                .execute(Command::parse_text(name, args).unwrap().into())
                .result
                .unwrap()
        };
        run("track add", &["Keys"]);
        run("note add", &["t1", "60", "0", "8"]);
        run("play", &[]);
        run("track plugin", &["t1", "ff.fixture"]);
        run("seek", &["0"]);
        assert_eq!(
            ff_clap::fixture_instances(),
            (1, 0),
            "reuse the prepared assignment"
        );
        let before = run("state", &[]);
        let revision = session.status().revision;
        let assignment =
            || Command::parse_text("track plugin", &["t1", "ff.fixture.broken"]).unwrap();
        let rename = Command::parse_text("track rename", &["t1", "Changed"]).unwrap();
        for request in [
            Request::Command(assignment()),
            Request::Batch(vec![(1, rename), (2, assignment())]),
        ] {
            let error = session.execute(request).result.unwrap_err();
            assert_eq!(error.code, "clap_unavailable");
            assert_eq!(run("state", &[]), before);
            assert_eq!(session.status().revision, revision);
        }
        assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 0);
        assert_eq!(ff_clap::fixture_instances(), (1, 0));
        assert!(session.status().transport.playing);
    }

    #[test]
    fn history_restores_a_missing_plugin_without_displacing_live_audio() {
        if !super::plugin_fixture::in_fixture(
            "session::tests::history_restores_a_missing_plugin_without_displacing_live_audio",
        ) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.ffp");
        std::fs::write(&path, include_str!("../tests/fixtures/plugin-track.ffp")).unwrap();
        let session = clap_session(Some(path));
        let run = |name, args: &[&str]| {
            session
                .execute(Command::parse_text(name, args).unwrap().into())
                .result
        };
        run("track patch", &["t2", "factory:init"]).unwrap();
        run("undo", &[]).expect("stopped undo restores the unavailable assignment");
        run("play", &[]).unwrap();
        run("track remove", &["t2"]).unwrap();
        run("undo", &[]).expect("undo restores the removed track during playback");
        let project = session.snapshot();
        let track = project.track("t2").unwrap();
        assert_eq!(track.clap_id(), Some("ff.fixture.missing"));
        assert_eq!(track.notes()[0].id(), "n3");

        run("track mute", &["t2", "off"]).unwrap();
        run("track plugin", &["t2", "ff.fixture"]).unwrap();
        run("seek", &["0"]).unwrap();
        let before = session.status();
        assert_eq!(run("undo", &[]).unwrap_err().code, "clap_unavailable");
        assert_eq!(session.status().revision, before.revision);
        assert_eq!(
            session.snapshot().track("t2").unwrap().clap_id(),
            Some("ff.fixture")
        );
    }

    #[test]
    fn audio_clip_send_is_audible_in_the_return_and_visible_in_meters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.ffp");
        ff_core::Project::new("audio send").save(&path).unwrap();
        let session = metered_session(Some(path));
        let run = |name, args: &[&str]| {
            session
                .execute(Request::Command(
                    Command::parse_text(name, args).expect("valid command"),
                ))
                .result
                .expect("command succeeds")
        };
        let source = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/tone-stereo.flac"
        );
        // Leave room for the live pan and send ramps to settle before the clip.
        run("audio import", &[source, "--start", "0.125"]);
        run("track pan", &["t1", "1"]);
        run("return add", &["wet"]);
        run("send set", &["t1", "r1", "-6"]);
        run("play", &[]);
        let deadline = Instant::now() + Duration::from_secs(1);
        let levels = loop {
            let levels = run("meters", &[]);
            if levels["strips"][0]["right_dbfs"].is_number() || Instant::now() >= deadline {
                break levels;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let track = &levels["strips"][0];
        let ret = &levels["strips"][1];
        assert_eq!(track["id"], "t1");
        assert_eq!(ret["id"], "r1");
        let peak = |row: &Value| row["right_dbfs"].as_f64().expect("audible channel");
        assert!(peak(track) > -12.0);
        assert!((peak(track) - peak(ret) - 6.0).abs() < 0.2, "{levels}");
        assert_eq!(track["left_dbfs"], Value::Null);
        assert_eq!(ret["left_dbfs"], Value::Null);
        let offline = run("measure", &["--return", "r1"]);
        assert!(offline["peak_dbfs"].as_f64().unwrap() > -18.0);
    }
}
