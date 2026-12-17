//! The device-independent audio callback and its session-side controls.

use std::{
    collections::{BTreeMap, VecDeque},
    mem,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use ff_core::{
    ClapSound, ClapTargetKey, CommandError, Document, KitPreview, Patch, Pitch, PreviewNote,
    Project, Ticks, Track, TrackKey, TrackKind,
};
use ff_dsp::{
    AudioPool, Audition, EqSpectrumTap, LiveChange, MeterBank, Mixer, PreparedHosted, Ramp,
    Retired, live_changes, open_lane_fades,
};
use rtrb::{Consumer, Producer, PushError, RingBuffer};

pub use crate::transport::{Loop, TransportCommand, TransportStatus};
use crate::{
    click::{Click, CountIn},
    history::{
        self, Callback, Cause, HistoryTap, MasterHistory, Stamp, Transport as HistoryTransport,
    },
    media::{self, AudioCache, Peaks},
    midi::{MidiClock, MidiNote, MidiRouter, Source},
    recorder::{self, Capture, Recorder, Take},
    transport::{Playhead, Transport},
};

mod hum;
#[cfg(test)]
mod tests;

use hum::{Fence, HumOutput};
pub use hum::{HumClock, HumStamp, HumWorker};

#[derive(Debug)]
enum Message {
    Transport(TransportCommand, u64),
    Reset(Box<State>, Vec<(usize, usize)>),
    Tempo(f64),
    Loop(Loop),
    Edit(LiveChange, Option<Commit>),
    UpdateFence,
    Audition(Audition),
    PlaybackStamp(Stamp, f64, usize),
    DiscardPreview(Range<u64>),
    Midi(Box<Source>),
    Hum(Box<HumOutput>),
    Arm(Option<TrackKey>),
    Record(bool, u64),
    Click(bool),
    CountIn(bool),
}

#[derive(Debug)]
struct Commit {
    serials: Range<u64>,
    first_id: u64,
}

#[derive(Debug)]
struct Snapshot {
    project: Project,
    pool: AudioPool,
    stamp: Stamp,
}

// These handles belong to one staged document transition, not a global cache.
pub(crate) type Assignments = BTreeMap<TrackKey, (String, PreparedHosted)>;

#[derive(Debug)]
enum Pending {
    Control(Message),
    Stamp(Stamp),
    Update(Arc<Snapshot>, Option<(TrackKey, Commit)>, Assignments),
    Reset(Arc<Snapshot>, u64),
}

#[derive(Debug, Default)]
struct Prepared {
    messages: VecDeque<Message>,
    awaiting_fence: bool,
}

#[derive(Debug)]
struct State {
    transport: Transport,
    mixer: Mixer,
    armed: Option<TrackKey>,
    midi_project: u64,
}

impl State {
    fn new(project: &Project, rate: u32, pool: &AudioPool, midi_project: u64) -> Self {
        Self {
            transport: Transport::new(project, rate),
            mixer: Mixer::live_with(project, rate, pool),
            armed: first_track(project),
            midi_project,
        }
    }
}

#[derive(Debug)]
enum Returned {
    Edit {
        _state: Retired,
    },
    Audition {
        _state: Audition,
    },
    AuditionStarted,
    UpdateApplied,
    Project {
        _state: Box<State>,
        _lane_fades: Vec<(usize, usize)>,
    },
    Midi {
        _source: Box<Source>,
    },
    Hum {
        _source: Box<HumOutput>,
    },
}

/// Owns the mixer and the playback clock on the audio thread.
#[derive(Debug)]
pub struct LiveEngine {
    receive: Consumer<Message>,
    retire: Producer<Returned>,
    playhead: Arc<Playhead>,
    meters: Arc<MeterBank>,
    eq_tap: Arc<EqSpectrumTap>,
    state: State,
    applied: u64,
    midi: Option<Box<Source>>,
    midi_clock: Arc<MidiClock>,
    hum: Option<Box<HumOutput>>,
    held: [usize; 128],
    dropped: Arc<AtomicU64>,
    capture: Capture,
    click: Click,
    metronome: MetronomeSettings,
    count_in: Option<CountIn>,
    plugin_overloads: u64,
    audition_gain: Ramp<1>,
    playback_stamp: Stamp,
    history: Option<HistoryTap>,
}

/// Prepares and sends changes from the session thread.
#[derive(Debug)]
pub struct EngineInput {
    send: Producer<Message>,
    retired: Consumer<Returned>,
    pending: VecDeque<Pending>,
    prepared: Prepared,
    audition_waiting: Option<Audition>,
    audition_in_flight: bool,
    desired_stamp: Stamp,
    sent_stamp: Stamp,
    sequence: u64,
    rate: u32,
    playhead: Arc<Playhead>,
    desired: Arc<Snapshot>,
    sent: Arc<Snapshot>,
    audio_cache: AudioCache,
    armed: Option<TrackKey>,
    dropped: Arc<AtomicU64>,
    midi_clock: Arc<MidiClock>,
    hum: Option<Arc<Fence>>,
    recorder: Recorder,
    recording: bool,
    metronome: MetronomeSettings,
    plugins: Option<Plugins>,
    pub(crate) history: Option<MasterHistory>,
}

#[derive(Debug, Default)]
struct MetronomeSettings {
    playback: bool,
    count_in: bool,
}

#[derive(Debug, Default)]
struct Plugins {
    errors: BTreeMap<ClapTargetKey, CommandError>,
    states: BTreeMap<ClapTargetKey, HostedState>,
}

#[derive(Debug)]
struct HostedState {
    handle: ff_clap::StateHandle,
    saved: u64,
    applied: Arc<()>,
}

impl HostedState {
    fn holds(&self, sound: &ClapSound) -> bool {
        Arc::ptr_eq(&self.applied, sound.revision())
    }

    fn record_revision(&mut self, sound: &ClapSound) {
        self.applied = Arc::clone(sound.revision());
    }

    fn rollback_bytes(&self, old: &ClapSound) -> Result<Arc<[u8]>, ff_clap::ClapError> {
        if self.holds(old)
            && self.handle.generation() == self.saved
            && let Some(bytes) = old.state()
        {
            return Ok(Arc::clone(bytes));
        }
        // A live edit or an uncaptured factory state may not match stored bytes.
        self.handle
            .snapshot()?
            .bytes
            .ok_or(ff_clap::ClapError::StateLoad(
                "no previous state to restore",
            ))
    }
}

pub(crate) struct PluginCapture {
    pub(crate) id: String,
    pub(crate) key: ClapTargetKey,
    pub(crate) sound: ClapSound,
    pub(crate) state: ff_clap::StateSnapshot,
    pub(crate) instance: ff_clap::StateHandle,
}

impl LiveEngine {
    /// Allocates the callback state and its control channel before playback.
    pub fn new(project: &Project, rate: u32, meters: Arc<MeterBank>) -> (Self, EngineInput) {
        Self::new_with_audio(project, rate, meters, None)
    }

    /// Prepares a live engine, resolving audio references beside the project file.
    pub fn new_with_audio(
        project: &Project,
        rate: u32,
        meters: Arc<MeterBank>,
        path: Option<&Path>,
    ) -> (Self, EngineInput) {
        Self::new_with_plugins(project, rate, meters, path, true)
    }

    pub(crate) fn new_with_plugins(
        project: &Project,
        rate: u32,
        meters: Arc<MeterBank>,
        path: Option<&Path>,
        plugins: bool,
    ) -> (Self, EngineInput) {
        let mut audio_cache = AudioCache::default();
        audio_cache.set_project_path(path);
        let snapshot = Arc::new(Snapshot {
            project: project.clone(),
            pool: audio_cache.sync(project, rate),
            stamp: Stamp::default(),
        });
        let (send, receive) = RingBuffer::new(128);
        let (retire, retired) = RingBuffer::new(128);
        let playhead = Arc::new(Playhead::default());
        let (capture, recorder) = recorder::channel();
        let dropped = Arc::default();
        let midi_clock = Arc::default();
        let mut state = State::new(project, rate, &snapshot.pool, 0);
        let plugins = plugins.then(|| {
            let mut plugins = Plugins::default();
            state
                .mixer
                .prepare_hosted(project, |track, id| plugins.prepare(track, id, rate, None));
            state
                .mixer
                .prepare_live_effects(project, &mut |id, sound, activate| {
                    plugins.prepare_effect(id, sound, activate);
                });
            plugins
        });
        (
            Self {
                receive,
                retire,
                playhead: Arc::clone(&playhead),
                meters,
                eq_tap: Arc::default(),
                state,
                applied: 0,
                midi: None,
                midi_clock: Arc::clone(&midi_clock),
                hum: None,
                held: [0; 128],
                dropped: Arc::clone(&dropped),
                capture,
                click: Click::new(rate),
                metronome: MetronomeSettings::default(),
                count_in: None,
                plugin_overloads: 0,
                audition_gain: Ramp::new([1.0]),
                playback_stamp: Stamp::default(),
                history: None,
            },
            EngineInput {
                send,
                retired,
                pending: VecDeque::new(),
                prepared: Prepared::default(),
                audition_waiting: None,
                audition_in_flight: false,
                desired_stamp: Stamp::default(),
                sent_stamp: Stamp::default(),
                sequence: 0,
                rate,
                playhead,
                desired: Arc::clone(&snapshot),
                sent: snapshot,
                audio_cache,
                armed: first_track(project),
                dropped,
                midi_clock,
                hum: None,
                recorder,
                recording: false,
                metronome: MetronomeSettings::default(),
                plugins,
                history: None,
            },
        )
    }

    /// Replaces the shared live watched-EQ spectrum tap used by the audio callback.
    #[must_use]
    pub fn with_eq_tap(mut self, eq_tap: Arc<EqSpectrumTap>) -> Self {
        self.eq_tap = eq_tap;
        self
    }

    /// Attaches a master playback history to this engine and its input owner.
    #[must_use]
    pub fn with_history(mut self, input: &mut EngineInput) -> Self {
        let (tap, history) = history::channel(input.rate);
        self.history = Some(tap);
        input.history = Some(history);
        self
    }

    pub(crate) fn reset_history(&mut self) {
        if let Some(history) = &mut self.history {
            history.reset();
        }
    }

    /// Returns a handle to this engine's live watched-EQ spectrum tap.
    pub fn eq_tap(&self) -> Arc<EqSpectrumTap> {
        Arc::clone(&self.eq_tap)
    }

    /// Fills interleaved stereo audio without allocating, freeing, locking or doing IO.
    pub fn process(&mut self, out: &mut [f32]) {
        self.process_at(out, Instant::now());
    }

    /// Fills interleaved stereo using the supplied monotonic callback start instant.
    pub fn process_at(&mut self, out: &mut [f32], at: Instant) {
        self.read_controls();
        self.state.mixer.sync_eq_tap(&self.eq_tap);
        let (mut stereo, remainder) = out.as_chunks_mut::<2>();
        let frames = stereo.len();
        self.wrap();
        self.read_hum(frames);
        self.read_midi(frames);
        while !stereo.is_empty() {
            let playing = self.state.transport.playing;
            if playing {
                self.schedule();
            }
            let transport = &self.state.transport;
            let clock = transport.clock;
            let mut len = transport.span(stereo.len());
            if let Some(count_in) = &self.count_in {
                // Hosted blocks cannot cross the transition from monitoring to playback.
                len = count_in.span(len);
            } else if playing {
                // Put each preview into the hosted batch before processing its onset.
                len = self.capture.preview_span(clock, transport.frame, len);
            }
            let offset = frames - stereo.len();
            let (span, rest) = stereo.split_at_mut(len);
            stereo = rest;
            let origin = transport.frame;
            self.plugin_overloads += self.state.mixer.refill_hosted(
                len,
                transport.project_frame(),
                |frame| transport.block_time(frame),
                |beat| clock.frame_at(beat),
            );
            for (offset, frame) in span.iter_mut().enumerate() {
                if playing && offset != 0 {
                    self.state.mixer.schedule_live(|beat| clock.frame_at(beat));
                }
                let time = self.state.transport.block_time(self.state.transport.frame);
                *frame = self.state.mixer.next_live_frame_at(
                    self.state.transport.project_frame(),
                    time,
                    |beat| clock.frame_at(beat) <= time.frame as f64,
                );
                self.trim_audition(frame);
                self.state.transport.advance();
            }
            if let Some(history) = &mut self.history {
                let transport = if self.count_in.is_some() {
                    HistoryTransport::CountIn
                } else if playing {
                    HistoryTransport::Playing
                } else {
                    HistoryTransport::Stopped
                };
                let callback = Callback {
                    at,
                    buffer: frames,
                    offset,
                    frames: len,
                    transport,
                };
                if transport == HistoryTransport::Playing {
                    let time = self.state.transport.block_time(origin);
                    history.capture(span, time.beat, time.tempo, self.playback_stamp, callback);
                } else {
                    history.idle(callback);
                }
            }
            if let Some(count_in) = &mut self.count_in {
                for frame in span {
                    count_in.mix(frame);
                }
            } else if playing && self.metronome.playback {
                for (offset, frame) in span.iter_mut().enumerate() {
                    self.click.mix(clock, origin + offset, frame);
                }
            }
            self.wrap();
            if self.count_in.as_ref().is_some_and(CountIn::finished) {
                self.count_in = None;
                self.start_capture(Some(self.state.transport.beat()));
            }
        }
        if let Some(history) = &mut self.history {
            history.finish(at);
        }
        remainder.fill(0.0);
        self.state.mixer.publish_meters(&self.meters, frames);
        self.state.mixer.publish_eq_tap(&self.eq_tap, frames);
        self.playhead.publish(
            &self.state.transport,
            self.applied,
            self.count_in.as_ref().is_some_and(CountIn::pulse),
        );
    }

    /// Number of hosted samples silenced and reset after exceeding event capacity.
    pub const fn plugin_overloads(&self) -> u64 {
        self.plugin_overloads
    }

    pub(crate) fn stop_hosted(&mut self) {
        self.state.mixer.stop_hosted();
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the bounded gain is applied to f32 samples"
    )]
    fn trim_audition(&mut self, frame: &mut [f32; 2]) {
        let [gain] = self
            .audition_gain
            .step()
            .unwrap_or_else(|| self.audition_gain.current());
        for sample in frame {
            *sample *= gain as f32;
        }
    }

    fn read_controls(&mut self) {
        while !self.retire.is_full() {
            let mixer = &mut self.state.mixer;
            if let Some(edit) = mixer.retired_patch() {
                self.retire(Returned::Edit { _state: edit });
            } else if let Some(audition) = self.state.mixer.retired_audition() {
                self.retire(Returned::Audition { _state: audition });
            } else {
                break;
            }
        }
        for _ in 0..self.receive.slots() {
            if self.retire.is_full() {
                break;
            }
            match self.receive.peek() {
                Ok(Message::Edit(change, _)) if !self.state.mixer.ready(change) => break,
                Ok(Message::Audition(_)) if !self.state.mixer.audition_ready() => break,
                _ => {}
            }
            let Ok(message) = self.receive.pop() else {
                break;
            };
            match message {
                Message::Transport(command, sequence) => self.apply_transport(command, sequence),
                Message::Click(on) => {
                    self.metronome.playback = on;
                    self.click.silence();
                    self.click.sync(&self.state.transport);
                }
                Message::CountIn(on) => self.metronome.count_in = on,
                Message::Record(active, sequence) => {
                    if active {
                        self.invalidate_hum(self.state.transport.beat());
                        if self.metronome.count_in && !self.state.transport.playing {
                            self.count_in =
                                Some(self.click.count_in(self.state.transport.count_in_clock()));
                        } else {
                            self.start_capture(None);
                        }
                    } else {
                        self.count_in = None;
                        self.capture.end(self.state.transport.beat());
                    }
                    self.applied = sequence;
                }
                Message::Reset(state, lane_fades) => self.reset(state, lane_fades),
                Message::Midi(mut source) => {
                    source.next = self.midi.take();
                    self.midi = Some(source);
                }
                Message::Hum(source) => {
                    self.end_hum_key(self.state.transport.beat());
                    if let Some(old) = self.hum.replace(source) {
                        self.retire(Returned::Hum { _source: old });
                    }
                    self.handoff();
                    if let Some(hum) = &self.hum {
                        hum.reset();
                    }
                }
                Message::Arm(track) => {
                    self.invalidate_hum(self.state.transport.beat());
                    self.clear_keys();
                    if let Some(old) = mem::replace(&mut self.state.armed, track) {
                        self.state.mixer.release_keyboard(old, None);
                    }
                }
                Message::Tempo(bpm) => {
                    self.state.transport.tempo(bpm);
                    self.state.mixer.set_live_tempo(bpm);
                    self.click.sync(&self.state.transport);
                    let clock = self.state.transport.clock;
                    self.state.mixer.retime_live(|beat| clock.frame_at(beat));
                }
                Message::Loop(region) => self.state.transport.set_loop(region),
                Message::Edit(change, commit) => self.apply_edit(change, commit),
                Message::UpdateFence => self.retire(Returned::UpdateApplied),
                Message::Audition(audition) => {
                    self.state.mixer.audition(audition);
                    self.retire(Returned::AuditionStarted);
                }
                Message::PlaybackStamp(stamp, gain, frames) => {
                    self.playback_stamp = stamp;
                    if frames != 0 {
                        self.audition_gain.set([gain], frames);
                    }
                }
                Message::DiscardPreview(serials) => self.acknowledge(&serials),
            }
        }
    }

    fn reset(&mut self, mut state: Box<State>, lane_fades: Vec<(usize, usize)>) {
        self.invalidate_hum(self.state.transport.beat());
        self.clear_keys();
        state.mixer.fade_open_lanes(
            &self.state.mixer,
            self.state.transport.project_frame(),
            &lane_fades,
        );
        self.stop_hosted();
        mem::swap(&mut self.state, &mut *state);
        self.audition_gain = Ramp::new([1.0]);
        self.playback_stamp = Stamp::default();
        self.reset_history();
        self.capture.discard_previews();
        self.click.silence();
        self.click.sync(&self.state.transport);
        self.retire(Returned::Project {
            _state: state,
            _lane_fades: lane_fades,
        });
    }

    fn start_capture(&mut self, floor: Option<f64>) {
        if !self.state.transport.playing {
            self.split_history(Cause::Play);
            self.click.sync(&self.state.transport);
            self.restart_live_sources();
        }
        self.state.transport.command(TransportCommand::Play);
        self.capture.begin(floor);
    }

    fn apply_transport(&mut self, command: TransportCommand, sequence: u64) {
        self.applied = sequence;
        if self.count_in.is_some() && matches!(command, TransportCommand::Play) {
            return;
        }
        let stopping = matches!(command, TransportCommand::Stop);
        let canceled = stopping && self.count_in.take().is_some();
        if stopping {
            self.state.mixer.release_audition();
            if canceled || self.capture.active {
                self.capture.end(self.state.transport.beat());
            }
        }
        let was_playing = self.state.transport.playing;
        // Stopping a count-in releases voices like Stop, but does not rewind.
        let jumped = canceled || self.state.transport.command(command);
        match command {
            TransportCommand::Stop => self.split_history(Cause::Play),
            TransportCommand::Play if !was_playing => self.split_history(Cause::Play),
            TransportCommand::Seek(_) if was_playing => self.split_history(Cause::Seek),
            _ => {}
        }
        if jumped {
            self.invalidate_hum(self.state.transport.beat());
            // A stopped seek moves the automation read position without cutting monitored keys.
            let release_keyboard = was_playing || stopping;
            if release_keyboard {
                self.clear_keys();
            }
            self.state.mixer.release_live(release_keyboard);
            if !was_playing || matches!(command, TransportCommand::Seek(_)) {
                self.state.mixer.snap_lanes();
            }
            self.click.silence();
        }
        if jumped || !was_playing {
            self.restart_live_sources();
        }
        if !was_playing || !matches!(command, TransportCommand::Play) {
            self.click.sync(&self.state.transport);
        }
        self.reposition();
    }

    fn apply_edit(&mut self, change: LiveChange, commit: Option<Commit>) {
        let transport = &self.state.transport;
        let clock = transport.clock;
        let mut replaced_armed = false;
        self.state.mixer.replaced_live_tracks(&change, |track| {
            let armed = self.state.armed == Some(track);
            self.capture
                .replace_track(track, armed, clock, transport.frame, transport.beat());
            replaced_armed |= armed;
        });
        if replaced_armed {
            self.invalidate_hum(self.state.transport.beat());
            self.clear_keys();
            // Input queued for the old assignment cannot start a key on its replacement.
            self.midi_clock
                .advance_route(2, Some(self.state.midi_project));
        }
        if let Some(commit) = commit {
            // Adopt the voice into the new schedule before its onset can be played again.
            self.state.mixer.adopt_previews(
                &change,
                |serial| {
                    commit
                        .serials
                        .contains(&serial)
                        .then(|| commit.first_id + (serial - commit.serials.start))
                },
                |beat| clock.frame_at(beat),
            );
            self.acknowledge(&commit.serials);
        }
        let project_frame = self.state.transport.project_frame();
        if let Some(retired) = self
            .state
            .mixer
            .change(change, project_frame, |beat| clock.frame_at(beat))
        {
            self.retire(Returned::Edit { _state: retired });
        }
    }

    fn acknowledge(&mut self, serials: &Range<u64>) {
        self.capture.acknowledge(
            serials,
            self.state.transport.clock,
            self.state.transport.frame,
        );
    }

    fn schedule(&mut self) {
        let clock = self.state.transport.clock;
        self.state.mixer.schedule_live(|beat| clock.frame_at(beat));
        while let Some(preview) = self.capture.due(clock, self.state.transport.frame) {
            self.state.mixer.preview_note(
                preview.track,
                preview.note.pitch,
                preview.note.velocity,
                preview.serial,
                preview.note.end(),
                |beat| clock.frame_at(beat),
            );
        }
    }

    fn clear_keys(&mut self) {
        self.held.fill(0);
        let mut source = self.midi.as_deref_mut();
        while let Some(current) = source {
            current.clear();
            source = current.next.as_deref_mut();
        }
    }

    fn read_midi(&mut self, buffer: usize) {
        let beat = self.state.transport.heard_beat(buffer);
        let capture = &mut self.capture;
        let mut link = &mut self.midi;
        let epoch = self.midi_clock.for_project(self.state.midi_project);
        let mixer = &mut self.state.mixer;
        let armed = self.state.armed;
        while let Some(source) = link {
            let disconnected = source.drain(&mut self.held, epoch, |note| {
                if let Some(track) = armed
                    && !dispatch(mixer, capture, track, note, beat, false)
                {
                    self.dropped.fetch_add(1, Relaxed);
                }
            });
            if disconnected && !self.retire.is_full() {
                let mut source = link.take().expect("the current MIDI source exists");
                *link = source.next.take();
                self.retire
                    .push(Returned::Midi { _source: source })
                    .expect("only the audio thread fills checked return slots");
            } else {
                link = &mut link.as_mut().expect("the current MIDI source exists").next;
            }
        }
    }

    fn handoff(&mut self) {
        let owns_keys = self.hum.as_ref().is_some_and(|hum| !hum.fence.closed());
        let epoch = self.midi_clock.stamp();
        if owns_keys == epoch.is_multiple_of(2) {
            if owns_keys {
                if let Some(track) = self.state.armed {
                    self.state.mixer.release_keyboard(track, None);
                }
                self.capture.close_keys(self.state.transport.beat());
                self.clear_keys();
            }
            self.midi_clock.advance_route(1, None);
        }
    }

    fn end_hum_key(&mut self, beat: f64) {
        let Some(hum) = self.hum.as_mut() else { return };
        let held = hum.held;
        hum.set_held(None);
        if let Some((pitch, _)) = held
            && let Some(track) = self.state.armed
        {
            dispatch(
                &mut self.state.mixer,
                &mut self.capture,
                track,
                MidiNote { pitch, velocity: 0 },
                beat,
                true,
            );
        }
    }

    fn invalidate_hum(&mut self, beat: f64) {
        self.end_hum_key(beat);
        if let Some(hum) = &self.hum {
            hum.reset();
        }
    }

    fn read_hum(&mut self, buffer: usize) {
        let Some(hum) = &self.hum else { return };
        if hum.fence.closed() {
            self.end_hum_key(self.state.transport.beat());
            self.handoff();
            if !self.retire.is_full()
                && let Some(source) = self.hum.take()
            {
                self.retire(Returned::Hum { _source: source });
            }
            return;
        }
        let route = hum.pending_route();
        if route.is_some()
            || hum
                .held
                .is_some_and(|(_, generation)| !hum.current(generation))
        {
            self.end_hum_key(self.state.transport.beat());
            if let (Some(hum), Some(route)) = (&self.hum, route) {
                hum.acknowledge(route);
            }
        }
        let Some(hum) = &mut self.hum else { return };
        let beat = self.state.transport.heard_beat(buffer);
        for _ in 0..hum.queued() {
            let (Some(edge), Some(track)) = (hum.pop(), self.state.armed) else {
                continue;
            };
            let note = edge.note;
            if (note.velocity == 0 && hum.held != Some((note.pitch, edge.generation)))
                || !hum.current(edge.generation)
            {
                continue;
            }
            if !dispatch(
                &mut self.state.mixer,
                &mut self.capture,
                track,
                note,
                beat,
                true,
            ) {
                hum.refuse();
                break;
            }
            hum.set_held((note.velocity > 0).then_some((note.pitch, edge.generation)));
        }
    }

    fn retire(&mut self, data: Returned) {
        self.retire
            .push(data)
            .expect("only the audio thread fills checked return slots");
    }

    fn reposition(&mut self) {
        let clock = self.state.transport.clock;
        self.state.mixer.position_live(|beat| clock.frame_at(beat));
        self.capture.position(clock, self.state.transport.frame);
    }

    fn restart_live_sources(&mut self) {
        self.state
            .mixer
            .restart_live_sources(self.state.transport.project_frame());
    }

    fn split_history(&mut self, cause: Cause) {
        if let Some(history) = &mut self.history {
            history.split(cause);
        }
    }

    fn wrap(&mut self) {
        if let Some(end) = self.state.transport.wrap() {
            self.split_history(Cause::Loop);
            self.invalidate_hum(end);
            self.capture.wrap(end, self.state.armed);
            self.click.sync(&self.state.transport);
            self.state.mixer.release_live(false);
            self.state.mixer.snap_lanes();
            self.reposition();
            self.restart_live_sources();
        }
    }
}

impl Plugins {
    fn prepare(
        &mut self,
        track: &Track,
        id: &str,
        rate: u32,
        prepared: Option<PreparedHosted>,
    ) -> Option<PreparedHosted> {
        let sound = track.clap_sound()?;
        let key = ClapTargetKey::Instrument(track.key());
        match prepared.map_or_else(
            || PreparedHosted::new(track.id(), id, rate, track.clap_state().cloned()),
            Ok,
        ) {
            Ok(prepared) => {
                self.register(key, sound, Ok(prepared.state_handle()));
                Some(prepared)
            }
            Err(error) => {
                self.register(key, sound, Err(error));
                None
            }
        }
    }

    fn prepare_effect(
        &mut self,
        id: &str,
        sound: &ClapSound,
        activate: &mut dyn FnMut() -> Result<ff_clap::StateHandle, CommandError>,
    ) {
        // Retained instances have already loaded the requested revision, or
        // rolled back to the previous one if the load failed.
        let key = ClapTargetKey::Effect(id.to_owned());
        if !self.states.contains_key(&key) {
            self.register(key, sound, activate());
        }
    }

    fn register(
        &mut self,
        key: ClapTargetKey,
        sound: &ClapSound,
        result: Result<ff_clap::StateHandle, CommandError>,
    ) {
        match result {
            Ok(handle) => {
                self.errors.remove(&key);
                self.states.insert(
                    key,
                    HostedState {
                        saved: handle.generation(),
                        handle,
                        applied: Arc::clone(sound.revision()),
                    },
                );
            }
            Err(error) => {
                self.errors.insert(key, error);
            }
        }
    }

    fn load_revisions(
        &mut self,
        before: &Project,
        after: &Project,
        restore: bool,
    ) -> Result<(), (ClapTargetKey, CommandError)> {
        let mut loaded = Vec::new();
        for (_, id, sound) in after.clap_targets() {
            let key = after.clap_key(id);
            let Some(state) = self.states.get_mut(&key) else {
                continue;
            };
            if state.holds(sound) && !restore {
                continue;
            }
            let (Some(old), Some(bytes)) = (before.clap_sound_for_key(&key), sound.state()) else {
                continue;
            };
            if !old.same_assignment(sound) {
                continue;
            }
            // A rejected load can have touched the plugin, and earlier targets in
            // the batch may already have loaded. Restore all attempted revisions.
            let result = state
                .rollback_bytes(old)
                .map_err(|error| state_load_error(id, &error))
                .and_then(|previous| {
                    let dirty_baseline =
                        (state.handle.generation() != state.saved).then_some(state.saved);
                    loaded.push((
                        key.clone(),
                        Arc::clone(&state.applied),
                        previous,
                        dirty_baseline,
                    ));
                    load_state(id, &state.handle, bytes)
                });
            match result {
                Ok(generation) => {
                    state.record_revision(sound);
                    state.saved = generation;
                }
                Err(error) => {
                    for (key, revision, previous, dirty_baseline) in loaded.into_iter().rev() {
                        let state = self
                            .states
                            .get_mut(&key)
                            .expect("loaded instance is still hosted");
                        if let Ok(generation) = state.handle.load(previous) {
                            state.applied = revision;
                            state.saved = dirty_baseline.unwrap_or(generation);
                        }
                    }
                    return Err((key, error));
                }
            }
        }
        Ok(())
    }
}

fn assignment_timeout() -> CommandError {
    CommandError::new(
        "clap_state",
        "CLAP assignment update timed out.",
        "Check the live audio output and retry.",
    )
}

fn snapshot_state(
    id: &str,
    handle: &ff_clap::StateHandle,
) -> Result<ff_clap::StateSnapshot, CommandError> {
    handle
        .snapshot()
        .map_err(|error| state_save_error(id, &error))
}

fn state_save_error(id: &str, error: &ff_clap::ClapError) -> CommandError {
    CommandError::new(
        "clap_state",
        format!("{id}: {error}"),
        "Check the plugin and retry.",
    )
}

fn load_state(
    id: &str,
    handle: &ff_clap::StateHandle,
    bytes: &Arc<[u8]>,
) -> Result<u64, CommandError> {
    handle
        .load(Arc::clone(bytes))
        .map_err(|error| state_load_error(id, &error))
}

fn state_load_error(id: &str, error: &ff_clap::ClapError) -> CommandError {
    CommandError::new(
        "clap_state_load",
        format!("{id}: {error}"),
        "Check the plugin and retry.",
    )
}

// Physical MIDI retains its existing monitor-on-recorder-backpressure behavior.
fn dispatch(
    mixer: &mut Mixer,
    capture: &mut Capture,
    track: TrackKey,
    note: MidiNote,
    beat: f64,
    require_capture: bool,
) -> bool {
    let recorded = capture.note(note, beat);
    if recorded || !require_capture {
        mixer.keyboard(track, note.pitch, note.velocity);
    }
    recorded
}

impl EngineInput {
    /// Queues a transport action.
    pub fn transport(&mut self, command: TransportCommand) {
        if matches!(command, TransportCommand::Stop) {
            self.audition_waiting = None;
            self.recording = false;
        } else if matches!(command, TransportCommand::Seek(_)) {
            self.finish_recording();
        }
        self.sequence += 1;
        self.push(Message::Transport(command, self.sequence));
    }

    /// Compiles and queues a single note on a patch, returning the note used.
    ///
    /// # Errors
    /// Returns a lookup error if the patch or optional track does not exist.
    ///
    /// # Panics
    /// Panics if a patch is registered with a non-melodic preview policy.
    pub fn audition(
        &mut self,
        patch: &str,
        pitch: Option<Pitch>,
        velocity: Option<u8>,
        length: Option<Ticks>,
        track: Option<&str>,
    ) -> Result<PreviewNote, CommandError> {
        let desired = Arc::clone(&self.desired);
        let (patch, _, preview) = desired.project.resolve_patch(patch)?;
        let note = preview
            .note(pitch, velocity, length)
            .expect("patch descriptors have a melodic preview policy");
        self.queue_preview(patch, note, track, &desired.pool)?;
        Ok(note)
    }

    pub(crate) fn audition_external(
        &mut self,
        patch: &Patch,
        note: PreviewNote,
        track: Option<&str>,
    ) -> Result<(), CommandError> {
        let pool = self
            .audio_cache
            .preview(std::iter::once(patch), self.rate)?;
        self.queue_preview(patch, note, track, &pool)
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the mixer uses f32 gain and nonnegative whole sample counts"
    )]
    fn queue_preview(
        &mut self,
        patch: &Patch,
        note: PreviewNote,
        track: Option<&str>,
        pool: &AudioPool,
    ) -> Result<(), CommandError> {
        let project = &self.desired.project;
        let gain = track
            .map(|id| project.track(id))
            .transpose()?
            .map_or(1.0, |track| 10.0_f32.powf(track.volume_db() as f32 / 20.0));
        let seconds = note.length.beats() * (60.0 / project.tempo());
        let frames = (seconds * f64::from(self.rate)).round() as usize;
        self.audition_waiting = Some(Audition::with_audio(
            patch,
            self.rate,
            note.pitch.midi(),
            note.velocity,
            frames,
            gain,
            pool,
        ));
        self.reclaim();
        Ok(())
    }

    /// Compiles and queues one mapped pad hit, or the fixed whole-kit phrase.
    ///
    /// # Errors
    /// Returns an error for an unknown or empty kit, an unmapped pad, or unavailable media.
    pub fn audition_kit(&mut self, kit: &str, selected: Option<Pitch>) -> Result<(), CommandError> {
        let desired = Arc::clone(&self.desired);
        self.audition_kit_from(&desired.project, kit, selected)
    }

    pub(crate) fn audition_kit_from(
        &mut self,
        project: &Project,
        kit: &str,
        selected: Option<Pitch>,
    ) -> Result<(), CommandError> {
        let (kit, id) = project.resolve_kit(kit)?;
        let preview = KitPreview::new(kit, selected)?;
        let targets: Vec<_> = kit
            .pads()
            .iter()
            .filter(|pad| preview.hits().any(|hit| hit.note == pad.note))
            .map(|pad| project.pad_patch(id.origin, pad).map(|patch| (pad, patch)))
            .collect::<Result<_, CommandError>>()?;
        let pool = self
            .audio_cache
            .preview(targets.iter().map(|&(_, patch)| patch), self.rate)?;
        self.audition_waiting = Some(Audition::kit(
            preview,
            targets.into_iter(),
            self.rate,
            &pool,
        ));
        self.reclaim();
        Ok(())
    }

    /// Toggles recording. Returns false without an armed track or while a prior end is pending.
    pub fn record(&mut self) -> bool {
        if self.recording {
            self.finish_recording();
        } else {
            let Some(track) = self.armed else {
                return false;
            };
            if self.recorder.take.is_some() {
                return false;
            }
            self.recorder.take = Some(Take::new(track));
            self.set_recording(true);
        }
        true
    }

    /// Enables or disables the live metronome.
    pub fn click(&mut self, on: bool) {
        if self.metronome.playback != on {
            self.metronome.playback = on;
            self.push(Message::Click(on));
        }
    }

    pub(crate) const fn click_enabled(&self) -> bool {
        self.metronome.playback
    }

    /// Enables or disables the one-bar count-in before recording from stop.
    pub fn count_in(&mut self, on: bool) {
        if self.metronome.count_in != on {
            self.metronome.count_in = on;
            self.push(Message::CountIn(on));
        }
    }

    pub(crate) fn playhead(&self) -> Arc<Playhead> {
        Arc::clone(&self.playhead)
    }

    pub(crate) const fn count_in_enabled(&self) -> bool {
        self.metronome.count_in
    }

    /// Whether the current take is active or counting in.
    pub const fn recording(&self) -> bool {
        self.recording
    }

    pub(crate) fn finish_recording(&mut self) {
        if self.recording {
            self.set_recording(false);
        }
    }

    fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
        self.sequence += 1;
        self.push(Message::Record(recording, self.sequence));
    }

    /// Drains capture messages and commits any completed passes or take.
    ///
    /// # Errors
    /// Returns a document error if a recorded batch cannot be applied.
    pub fn commit_recording(&mut self, document: &mut Document) -> Result<bool, CommandError> {
        let mut edited = false;
        while let Some(mut pass) = self.recorder.next_pass() {
            let first_id = document.next_note_number();
            if let Err(error) = pass.commit(document) {
                self.push(Message::DiscardPreview(pass.serials));
                return Err(error);
            }
            self.desired_stamp.revision = document.revision();
            self.update_with_commit(
                document.project(),
                Some((
                    pass.track,
                    Commit {
                        serials: pass.serials,
                        first_id,
                    },
                )),
                Assignments::new(),
            );
            edited = true;
        }
        Ok(edited)
    }

    pub(crate) fn wait_for_transport(&mut self, mut flush_simulated: impl FnMut()) -> bool {
        let deadline = Instant::now() + Duration::from_millis(250);
        while self.playhead.applied() < self.sequence {
            if self.send.is_abandoned() || Instant::now() >= deadline {
                return false;
            }
            self.reclaim();
            flush_simulated();
            if self.playhead.applied() < self.sequence {
                thread::sleep(Duration::from_millis(1));
            }
        }
        true
    }

    /// Replaces the live project and clears any audition.
    pub fn reset(&mut self, project: &Project) {
        if let Some(history) = &mut self.history {
            history.invalidate();
        }
        self.audition_waiting = None;
        self.desired_stamp = Stamp::default();
        self.finish_recording();
        let snapshot = self.snapshot(project);
        self.pending
            .push_back(Pending::Reset(snapshot, self.midi_clock.open_project()));
        self.armed = first_track(project);
        self.reclaim();
    }

    pub(crate) fn set_project_path(&mut self, path: Option<&Path>) {
        self.audio_cache.set_project_path(path);
    }

    /// Queues changes within the current document. Use [`Self::reset`] for a newly opened project.
    pub fn update(&mut self, project: &Project) {
        self.update_with_commit(project, None, Assignments::new());
    }

    pub(crate) fn update_prepared(
        &mut self,
        project: &Project,
        assignments: Assignments,
        stamp: Stamp,
    ) {
        self.desired_stamp = stamp;
        self.update_with_commit(project, None, assignments);
    }

    pub(crate) fn prepare_assignment(
        &self,
        track: &Track,
        id: &str,
        state: Option<Arc<[u8]>>,
        assignments: &mut Assignments,
    ) -> Result<(), CommandError> {
        if self.hosts_plugins() {
            let prepared = PreparedHosted::new(track.id(), id, self.rate, state)?;
            assignments.insert(track.key(), (id.to_owned(), prepared));
        }
        Ok(())
    }

    pub(crate) fn prepare_revisions(
        &mut self,
        before: &Project,
        after: &Project,
        assignments: &Assignments,
    ) -> Result<(), CommandError> {
        // New assignments were prepared at their batch line, before any later sets.
        for (&key, (plugin, hosted)) in assignments {
            if let Some(track) = after.track_by_key(key)
                && track.clap_id() == Some(plugin)
                && !before
                    .track_by_key(key)
                    .is_some_and(|old| old.same_clap_assignment(track))
                && let Some(bytes) = track.clap_state()
            {
                load_state(track.id(), &hosted.state_handle(), bytes)?;
            }
        }
        self.load_live_revisions(before, after, false)
    }

    pub(crate) fn load_live_revisions(
        &mut self,
        before: &Project,
        after: &Project,
        restore: bool,
    ) -> Result<(), CommandError> {
        if restore && self.hosts_plugins() && !self.wait_for_plugin_assignments() {
            return Err(assignment_timeout());
        }
        if let Some(plugins) = &mut self.plugins {
            plugins
                .load_revisions(before, after, restore)
                .map_err(|(_, error)| error)?;
        }
        Ok(())
    }

    fn update_with_commit(
        &mut self,
        project: &Project,
        committed: Option<(TrackKey, Commit)>,
        assignments: Assignments,
    ) {
        if self
            .armed
            .is_some_and(|key| project.track_by_key(key).is_none())
        {
            self.set_armed(None);
        }
        let snapshot = self.snapshot(project);
        // Supersede unheard edits, but not across controls, take commits or
        // schedule changes (including delete/undo, which must release holds).
        if committed.is_none()
            && assignments.is_empty()
            && let Some(Pending::Update(tail, None, previous)) = self.pending.back_mut()
            && previous.is_empty()
            && same_timeline(&tail.project, project)
        {
            *tail = snapshot;
        } else {
            self.pending
                .push_back(Pending::Update(snapshot, committed, assignments));
        }
        if self.armed.is_none() {
            self.set_armed(first_track(project));
        }
        self.reclaim();
    }

    fn snapshot(&mut self, project: &Project) -> Arc<Snapshot> {
        self.desired = Arc::new(Snapshot {
            project: project.clone(),
            pool: self.audio_cache.sync(project, self.rate),
            stamp: self.desired_stamp,
        });
        Arc::clone(&self.desired)
    }

    fn prepare_update(
        &mut self,
        snapshot: Arc<Snapshot>,
        mut committed: Option<(TrackKey, Commit)>,
        mut assignments: Assignments,
    ) {
        let before = &self.sent;
        let project = &snapshot.project;
        if project.tempo().to_bits() != before.project.tempo().to_bits() {
            self.prepared
                .messages
                .push_back(Message::Tempo(project.tempo()));
        }
        if project.loop_region() != before.project.loop_region() {
            self.prepared
                .messages
                .push_back(Message::Loop(project.loop_region().into()));
        }
        if let Some(plugins) = &mut self.plugins {
            let retained = |key: &ClapTargetKey| {
                project
                    .clap_sound_for_key(key)
                    .zip(before.project.clap_sound_for_key(key))
                    .is_some_and(|(current, old)| current.same_assignment(old))
            };
            plugins
                .errors
                .retain(|key, error| retained(key) && error.code() != "clap_state_load");
            plugins.states.retain(|key, _| retained(key));
            // Session edits validate before committing. Direct input updates reach
            // the owner here, still off the audio thread.
            if let Err((key, error)) = plugins.load_revisions(&before.project, project, false) {
                plugins.errors.insert(key, error);
            }
        }
        for mut change in live_changes(
            &before.project,
            project,
            self.rate,
            (&before.pool, &snapshot.pool),
        ) {
            if let Some(plugins) = &mut self.plugins {
                change.prepare_hosted(project, |track, id| {
                    let prepared = assignments
                        .remove(&track.key())
                        .filter(|(prepared_id, _)| prepared_id == id)
                        .map(|(_, hosted)| hosted);
                    plugins.prepare(track, id, self.rate, prepared)
                });
                change.prepare_live_effects(project, self.rate, &mut |id, sound, activate| {
                    plugins.prepare_effect(id, sound, activate);
                });
            }
            self.prepared.awaiting_fence |= change.replaces_instrument();
            let commit = committed.take_if(|(track, _)| change.notes_track() == Some(*track));
            self.prepared
                .messages
                .push_back(Message::Edit(change, commit.map(|(_, commit)| commit)));
        }
        if let Some((_, commit)) = committed {
            self.prepared
                .messages
                .push_back(Message::DiscardPreview(commit.serials));
        }
        if let Some(message) = self.prepare_stamp(snapshot.stamp) {
            self.prepared.messages.push_back(message);
        }
        if self.prepared.awaiting_fence {
            self.prepared.messages.push_back(Message::UpdateFence);
        }
        self.sent = snapshot;
    }

    fn prepare_reset(&mut self, snapshot: Arc<Snapshot>, midi_project: u64) {
        let mut state = Box::new(State::new(
            &snapshot.project,
            self.rate,
            &snapshot.pool,
            midi_project,
        ));
        if let Some(plugins) = &mut self.plugins {
            *plugins = Plugins::default();
            state.mixer.prepare_hosted(&snapshot.project, |track, id| {
                plugins.prepare(track, id, self.rate, None)
            });
            state
                .mixer
                .prepare_live_effects(&snapshot.project, &mut |id, sound, activate| {
                    plugins.prepare_effect(id, sound, activate);
                });
        }
        self.prepared.messages.push_back(Message::Reset(
            state,
            open_lane_fades(&self.sent.project, &snapshot.project),
        ));
        self.prepared.messages.push_back(Message::UpdateFence);
        self.prepared.awaiting_fence = true;
        self.sent_stamp = Stamp::default();
        self.sent = snapshot;
    }

    /// The track listening to the keyboard, if the project has one.
    pub fn armed(&self) -> Option<&str> {
        self.desired
            .project
            .track_by_key(self.armed?)
            .map(Track::id)
    }

    /// Routes the keyboard to a note track, returning false for other IDs.
    pub fn arm(&mut self, track: &str) -> bool {
        let Ok(track) = self.desired.project.note_track(track) else {
            return false;
        };
        self.set_armed(Some(track.key()));
        true
    }

    fn set_armed(&mut self, track: Option<TrackKey>) {
        if self.armed != track {
            self.finish_recording();
            self.armed = track;
            self.push(Message::Arm(track));
        }
    }

    /// Enables session-only hum input. Returns `None` during a take, without an
    /// armed track, or while a hum worker is already attached.
    pub fn enable_hum(&mut self) -> Option<HumWorker> {
        self.attach_hum(None)
    }

    pub(crate) fn attach_hum(
        &mut self,
        validity: Option<crate::input::InputValidity>,
    ) -> Option<HumWorker> {
        if self.recording
            || self.armed.is_none()
            || self.hum.as_ref().is_some_and(|fence| !fence.closed())
        {
            return None;
        }
        let (output, worker) = HumOutput::channel(validity);
        self.hum = Some(Arc::clone(&output.fence));
        self.push(Message::Hum(output));
        Some(worker)
    }

    /// Disables hum even during a take. The next output boundary closes its held key.
    pub fn disable_hum(&mut self) {
        if let Some(fence) = self.hum.take() {
            fence.close();
        }
    }

    /// Adds an independent MIDI source. Dropping the router releases its keys.
    pub fn midi_router(&mut self) -> MidiRouter {
        let (router, source) =
            MidiRouter::live(Arc::clone(&self.dropped), Arc::clone(&self.midi_clock));
        self.push(Message::Midi(Box::new(source)));
        router
    }

    pub(crate) fn dropped_midi(&self) -> u64 {
        self.dropped.load(Relaxed)
    }

    pub(crate) fn waveforms(&self) -> BTreeMap<String, Arc<Peaks>> {
        self.audio_cache.waveforms()
    }

    pub(crate) fn missing_audio(&self) -> Vec<String> {
        media::missing_audio(&self.desired.project, |file| {
            self.desired.pool.get(file).is_some()
        })
        .into_keys()
        .map(str::to_owned)
        .collect()
    }

    /// Load failure for the most recently prepared CLAP instrument or insert with this ID.
    pub fn plugin_error(&self, id: &str) -> Option<&CommandError> {
        self.plugins
            .as_ref()?
            .errors
            .get(&self.desired.project.clap_key(id))
    }

    pub(crate) fn plugin_errors(&self) -> BTreeMap<String, String> {
        let Some(plugins) = &self.plugins else {
            return BTreeMap::new();
        };
        plugins
            .errors
            .iter()
            .filter_map(|(key, error)| {
                Some((
                    self.desired.project.clap_id_for_key(key)?.to_owned(),
                    error.message().to_owned(),
                ))
            })
            .collect()
    }

    /// Control handle for the most recently prepared live instance of this effect.
    pub fn effect_state_handle(&self, effect: &str) -> Option<&ff_clap::StateHandle> {
        if !effect.starts_with('i') {
            return None;
        }
        self.plugins
            .as_ref()?
            .states
            .get(&ClapTargetKey::Effect(effect.to_owned()))
            .map(|state| &state.handle)
    }

    pub(crate) fn assignment_failed(&self, track: &Track) -> bool {
        // The error may belong to an older assignment while an edit waits to be sent.
        self.plugins.as_ref().is_some_and(|plugins| {
            plugins
                .errors
                .contains_key(&ClapTargetKey::Instrument(track.key()))
        }) && self
            .sent
            .project
            .track_by_key(track.key())
            .is_some_and(|sent| {
                sent.same_clap_assignment(track)
                    || (sent.clap_id().is_none() && track.clap_id().is_none())
            })
    }

    pub(crate) fn plugin_state_handle(
        &self,
        key: &ClapTargetKey,
        sound: &ClapSound,
    ) -> Option<&ff_clap::StateHandle> {
        // An edit waiting behind a processor fence must not open/capture the old instance.
        if !self
            .sent
            .project
            .clap_sound_for_key(key)
            .is_some_and(|sent| sent.same_assignment(sound))
        {
            return None;
        }
        self.plugins
            .as_ref()?
            .states
            .get(key)
            .map(|state| &state.handle)
    }

    pub(crate) fn plugin_latency(
        &mut self,
        id: &str,
        sound: &ClapSound,
    ) -> Result<Option<u32>, crate::RequestError> {
        if !self.hosts_plugins() {
            return Ok(None);
        }
        let unavailable = |detail: &str| {
            crate::RequestError::new(
                "clap_unavailable",
                format!("{id}: CLAP plugin {:?}: {detail}", sound.clap_id()),
                "Check the live audio output and retry.",
            )
        };
        if !self.wait_for_plugin_assignments() {
            return Err(unavailable("assignment update timed out"));
        }
        if let Some(error) = self.plugin_error(id) {
            return Err(error.into());
        }
        let handle = self
            .plugin_state_handle(&self.desired.project.clap_key(id), sound)
            .ok_or_else(|| unavailable("no live instance"))?;
        handle
            .latency()
            .map(Some)
            .map_err(|error| unavailable(&error.to_string()))
    }

    pub(crate) const fn rate(&self) -> u32 {
        self.rate
    }

    pub(crate) const fn hosts_plugins(&self) -> bool {
        self.plugins.is_some()
    }

    pub(crate) fn plugins_dirty(&self, project: &Project) -> bool {
        self.plugins.as_ref().is_some_and(|plugins| {
            plugins.states.iter().any(|(key, state)| {
                state.handle.generation() != state.saved
                    && self
                        .sent
                        .project
                        .clap_sound_for_key(key)
                        .zip(project.clap_sound_for_key(key))
                        .is_some_and(|(sent, sound)| sound.same_assignment(sent))
            })
        })
    }

    pub(crate) fn wait_for_plugin_assignments(&mut self) -> bool {
        // The latest assignment can be queued behind a processor retirement fence.
        let deadline = Instant::now() + Duration::from_millis(250);
        while !Arc::ptr_eq(&self.sent, &self.desired) || !self.prepared.messages.is_empty() {
            self.reclaim();
            if self.send.is_abandoned() || Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }

    pub(crate) fn capture_plugins(
        &mut self,
        project: &Project,
        mut select: impl FnMut(&str, &str, &ClapSound) -> bool,
    ) -> Result<Vec<PluginCapture>, CommandError> {
        if !self.hosts_plugins() {
            return Ok(Vec::new());
        }
        let selected: Vec<_> = project
            .clap_targets()
            .filter(|&(owner, id, sound)| select(owner, id, sound))
            .collect();
        if selected.is_empty() {
            return Ok(Vec::new());
        }
        if !self.wait_for_plugin_assignments() {
            return Err(assignment_timeout());
        }
        selected
            .into_iter()
            .filter_map(|(_, id, sound)| {
                let key = project.clap_key(id);
                let handle = self.plugin_state_handle(&key, sound)?;
                Some(snapshot_state(id, handle).map(|state| PluginCapture {
                    id: id.into(),
                    key,
                    sound: sound.clone(),
                    state,
                    instance: handle.clone(),
                }))
            })
            .collect()
    }

    pub(crate) fn capture_edited_param(
        &mut self,
        previous: &PluginCapture,
    ) -> Result<(Arc<[u8]>, u64), CommandError> {
        let id = &previous.id;
        let snapshot = snapshot_state(id, &previous.instance).and_then(|snapshot| {
            snapshot
                .bytes
                .map(|bytes| (bytes, snapshot.generation))
                .ok_or_else(|| {
                    state_save_error(
                        id,
                        &ff_clap::ClapError::StateSave("plugin has no state extension"),
                    )
                })
        });
        if snapshot.is_err() {
            self.restore_param_capture(previous)?;
        }
        snapshot
    }

    pub(crate) fn restore_param_capture(
        &mut self,
        previous: &PluginCapture,
    ) -> Result<(), CommandError> {
        let bytes = previous
            .state
            .bytes
            .as_ref()
            .expect("captured state before live edit");
        let generation = load_state(&previous.id, &previous.instance, bytes)?;
        let state = self.param_edit_instance(previous);
        if state.saved == previous.state.generation {
            state.saved = generation;
        }
        Ok(())
    }

    pub(crate) fn record_applied_state(
        &mut self,
        capture: &PluginCapture,
        sound: &ClapSound,
        generation: u64,
    ) {
        let state = self.param_edit_instance(capture);
        state.record_revision(sound);
        state.saved = generation;
    }

    fn param_edit_instance(&mut self, capture: &PluginCapture) -> &mut HostedState {
        self.plugins
            .as_mut()
            .and_then(|plugins| plugins.states.get_mut(&capture.key))
            .filter(|state| state.handle.same_instance(&capture.instance))
            .expect("the session keeps the captured instance installed during the edit")
    }

    pub(crate) fn acknowledge_plugins(&mut self, captures: &[PluginCapture]) {
        if let Some(plugins) = &mut self.plugins {
            for capture in captures {
                if let Some(state) = plugins.states.get_mut(&capture.key)
                    && state.handle.same_instance(&capture.instance)
                    && state.holds(&capture.sound)
                {
                    state.saved = capture.state.generation;
                }
            }
        }
    }

    /// Reads the position most recently published by the audio thread.
    pub fn status(&self) -> TransportStatus {
        self.playhead.read(&self.desired.project)
    }

    /// Destroys data returned from the audio thread and forwards waiting controls.
    pub fn reclaim(&mut self) {
        if let Some(history) = &mut self.history {
            history.drain();
        }
        while let Ok(returned) = self.retired.pop() {
            match returned {
                Returned::AuditionStarted => self.audition_in_flight = false,
                Returned::UpdateApplied => self.prepared.awaiting_fence = false,
                _ => {}
            }
        }
        if self.send.is_abandoned() {
            self.pending.clear();
            self.prepared.messages.clear();
            self.audition_waiting = None;
            return;
        }
        while !self.send.is_full() {
            let Some(message) = self.next_message() else {
                break;
            };
            if let Err(PushError::Full(message)) = self.send.push(message) {
                self.prepared.messages.push_front(message);
                return;
            }
        }
        if self.pending.is_empty() && self.prepared.messages.is_empty() {
            self.send_waiting_audition();
        }
    }

    fn next_message(&mut self) -> Option<Message> {
        loop {
            if let Some(message) = self.prepared.messages.pop_front() {
                return Some(message);
            }
            // Only one batch transferring track instruments can be outstanding.
            // Waiting snapshots contain no compiled maps to retire or fade through.
            if self.prepared.awaiting_fence
                && !matches!(
                    self.pending.front(),
                    Some(Pending::Control(_) | Pending::Stamp(_))
                )
            {
                return None;
            }
            match self.pending.pop_front()? {
                Pending::Control(message) => return Some(message),
                Pending::Stamp(stamp) => {
                    if let Some(message) = self.prepare_stamp(stamp) {
                        return Some(message);
                    }
                }
                Pending::Update(snapshot, committed, assignments) => {
                    self.prepare_update(snapshot, committed, assignments);
                }
                Pending::Reset(snapshot, midi_project) => {
                    self.prepare_reset(snapshot, midi_project);
                }
            }
        }
    }

    fn send_waiting_audition(&mut self) {
        // Ordinary controls go first. Only one audition can be in the ring;
        // the latest extra request waits here until the callback starts it.
        if !self.audition_in_flight
            && !self.send.is_full()
            && let Some(audition) = self.audition_waiting.take()
        {
            self.send
                .push(Message::Audition(audition))
                .expect("only this producer can fill the ring");
            self.audition_in_flight = true;
        }
    }

    pub(crate) fn set_playback_stamp(&mut self, stamp: Stamp) {
        if self.desired_stamp != stamp {
            self.desired_stamp = stamp;
            self.pending.push_back(Pending::Stamp(stamp));
            self.reclaim();
        }
    }

    fn prepare_stamp(&mut self, stamp: Stamp) -> Option<Message> {
        let old = mem::replace(&mut self.sent_stamp, stamp);
        if old == stamp {
            return None;
        }
        let db = |stamp: Stamp| stamp.ab.and_then(|ab| ab.match_gain_db).unwrap_or(0.0);
        let frames = if db(old).to_bits() == db(stamp).to_bits() {
            0
        } else {
            (self.rate / 100).max(1) as usize
        };
        Some(Message::PlaybackStamp(
            stamp,
            10.0_f64.powf(db(stamp) / 20.0),
            frames,
        ))
    }

    fn push(&mut self, message: Message) {
        self.pending.push_back(Pending::Control(message));
        self.reclaim();
    }
}

fn same_timeline(before: &Project, after: &Project) -> bool {
    before.tempo().to_bits() == after.tempo().to_bits()
        && before.loop_region() == after.loop_region()
        && before.tracks().len() == after.tracks().len()
        && before
            .tracks()
            .iter()
            .zip(after.tracks())
            .all(|(a, b)| a.key() == b.key() && a.clips() == b.clips())
}

fn first_track(project: &Project) -> Option<TrackKey> {
    project
        .tracks()
        .iter()
        .find(|track| track.kind() == TrackKind::Notes)
        .map(|track| track.key())
}
