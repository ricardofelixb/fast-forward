pub(crate) mod hosted;
#[cfg(test)]
mod tests;

use std::{mem, sync::Arc};

use ff_clap::BlockTime;
use ff_core::{
    Block, CatalogEntry, CatalogOrigin, CatalogPayload, CommandError, ControlOwner, Cursor,
    KitPreview, Lane, Master, Pad, Patch, Project, ReturnEffect, Sounding, Track, TrackKey,
    TrackKind,
};

use crate::{
    AudioPool, CompiledPatch, LiveTelemetry, Mixer, PrepareEffect, Schedule, TrackMixer,
    audio::AudioLane,
    automation::{
        AutomationFrame, BlockLanes, EqLane, ParamLane, block_lanes, cutoff_lane, enabled_eq_lanes,
        hold_lane, owner_params, prepare_eq_lanes, prepare_owner_params, prepare_params,
        resolved_params,
    },
    blocks::{BlockDsp, osc_pitch, same_osc_unison},
    effects::{Effect, QUIET, Stereo},
    frames, graph,
    inserts::{InsertChain, InsertEdit, compressor_lanes, insert_number, same_clap_assignment},
    instrument::Instrument,
    master::master_gains,
    ramp::Ramp,
    returns::{BusSettings, EffectChain, ReturnFader, ReturnMixer},
    strip::{
        MixerLanes, Sends, automated_gain, base_gain, mixer_lane, mixer_lanes, pan_gains,
        volume_lane,
    },
    voice::{NoteOn, Origin, end_beat},
};

#[derive(Debug)]
pub(crate) struct LiveSchedule {
    track: Arc<Track>,
    next: Cursor,
    pan: Ramp<2>,
    audible: Ramp<1>,
    static_gain: Ramp<2>,
    base: f32,
    lane: Option<Arc<Lane>>,
    lane_fade: Option<Fading<LaneSource>>,
    fading: Option<Fading<Instrument>>,
}

#[derive(Debug)]
enum LaneSource {
    Volume([f64; 2]),
    // A project open can bring a different pan as well as a different lane.
    Open { gains: [f64; 2], pan: [f64; 2] },
}

impl LaneSource {
    fn gain(&self, channel: usize, pan: f64) -> f64 {
        match *self {
            Self::Volume(volumes) => pan * volumes[channel],
            Self::Open {
                gains,
                pan: start_pan,
            } => {
                if pan < start_pan[channel] {
                    gains[channel] * pan / start_pan[channel]
                } else {
                    gains[channel]
                }
            }
        }
    }

    fn volume(&self, channel: usize, pan: f64, fallback: f64) -> f64 {
        match *self {
            Self::Volume(volumes) => volumes[channel],
            Self::Open { .. } => unpan(self.gain(channel, pan), pan, fallback),
        }
    }
}

fn unpan(gain: f64, pan: f64, fallback: f64) -> f64 {
    if pan > 0.0 { gain / pan } else { fallback }
}

#[derive(Debug)]
struct Fading<T> {
    source: T,
    start: usize,
    end: usize,
}

impl<T> Fading<T> {
    fn gain(&self, frame: usize) -> f32 {
        (self.end - frame) as f32 / (self.end - self.start) as f32
    }
}

/// Compiled graphs and their preview notes, prepared outside the audio callback.
#[derive(Debug)]
pub struct Audition {
    instrument: Instrument,
    hits: Box<[NoteOn]>,
    next_hit: usize,
    length: usize,
    gain: f32,
    elapsed: usize,
    quiet_frames: usize,
    quiet: usize,
    finished: bool,
}

impl Audition {
    /// Prepares one note, with its length in frames and a linear gain.
    pub fn new(
        patch: &Patch,
        rate: u32,
        pitch: u8,
        velocity: u8,
        length: usize,
        gain: f32,
    ) -> Self {
        Self::with_audio(
            patch,
            rate,
            pitch,
            velocity,
            length,
            gain,
            &AudioPool::default(),
        )
    }

    /// Prepares one note and resolves its samples from the pool.
    pub fn with_audio(
        patch: &Patch,
        rate: u32,
        pitch: u8,
        velocity: u8,
        length: usize,
        gain: f32,
        pool: &AudioPool,
    ) -> Self {
        let mut patch = Box::new(graph::build(Some(patch), rate, pool));
        patch.start(0, NoteOn::keyboard(pitch, velocity, 0));
        Self::prepared(
            Instrument::Plain(patch),
            Box::default(),
            length.max(1),
            gain,
            rate,
        )
    }

    /// Renders up to `limit` frames of a prepared audition offline, including its release.
    #[must_use]
    pub fn render(mut self, limit: usize) -> Vec<Stereo> {
        std::iter::from_fn(|| (!self.finished).then(|| self.sample()))
            .take(limit)
            .collect()
    }

    /// Prepares the routed graphs and absolute-time hits for a kit preview.
    ///
    /// # Panics
    /// Panics if `targets` contains more entries than a validated kit can hold in its routing table.
    pub fn kit<'a>(
        preview: KitPreview,
        targets: impl Iterator<Item = (&'a Pad, &'a Patch)>,
        rate: u32,
        pool: &AudioPool,
    ) -> Self {
        let at = |ms| frames(f64::from(ms) / 1_000.0, rate);
        let hits = preview
            .hits()
            .map(|hit| {
                let start = at(hit.start_ms);
                let end = at(hit.start_ms + hit.length_ms).max(start + 1);
                NoteOn::timed_keyboard(hit.note.midi(), hit.velocity, start, end)
            })
            .collect();
        Self::prepared(
            Instrument::kit(targets, rate, pool),
            hits,
            at(preview.duration_ms()).max(1),
            1.0,
            rate,
        )
    }

    fn prepared(
        instrument: Instrument,
        hits: Box<[NoteOn]>,
        length: usize,
        gain: f32,
        rate: u32,
    ) -> Self {
        Self {
            instrument,
            hits,
            next_hit: 0,
            length,
            gain,
            elapsed: 0,
            quiet_frames: frames(0.1, rate).max(1),
            quiet: 0,
            finished: false,
        }
    }

    fn cancel_hits(&mut self) {
        self.next_hit = self.hits.len();
    }

    fn release(&mut self) {
        self.cancel_hits();
        self.length = self.length.min(self.elapsed);
    }

    fn sample(&mut self) -> Stereo {
        if self.finished {
            return [0.0; 2];
        }
        if self.elapsed == self.length {
            self.instrument.release_keyboard(None, self.elapsed);
        }
        while let Some(&hit) = self.hits.get(self.next_hit)
            && hit.start == self.elapsed
        {
            self.instrument.trigger(hit, self.elapsed);
            self.next_hit += 1;
        }
        let out = self
            .instrument
            .sample(self.elapsed, None, None)
            .map(|sample| sample * self.gain);
        if self.elapsed >= self.length {
            if out.iter().all(|sample| sample.abs() < QUIET) {
                self.quiet += 1;
            } else {
                self.quiet = 0;
            }
            self.finished = self.quiet >= self.quiet_frames
                && self.instrument.voices_free(self.elapsed)
                && !self.instrument.pending();
        }
        self.elapsed += 1;
        out
    }
}

#[derive(Debug, Default)]
pub(crate) struct AuditionSlot {
    current: Option<Audition>,
    fading: Option<Fading<Audition>>,
}

impl AuditionSlot {
    pub(crate) fn mix(&mut self, frame: usize, out: &mut Stereo) {
        if let Some(current) = &mut self.current
            && !current.finished
        {
            let [l, r] = current.sample();
            out[0] += l;
            out[1] += r;
        }
        if let Some(fade) = &mut self.fading
            && frame < fade.end
        {
            let gain = fade.gain(frame);
            let [l, r] = fade.source.sample();
            out[0] += gain * l;
            out[1] += gain * r;
        }
    }
}

#[derive(Debug)]
struct Layout {
    slots: Vec<Option<Box<TrackMixer>>>,
    previous: Vec<Option<usize>>,
    sources: Vec<Stereo>,
    inserts: Vec<Option<InsertEdit>>,
}

#[derive(Debug)]
struct ReturnLayout {
    slots: Vec<Option<ReturnMixer>>,
    previous: Vec<Option<usize>>,
    sends: Vec<Sends>,
}

/// An edit prepared on the session thread before it reaches the mixer.
#[derive(Debug)]
pub struct LiveChange(Change);

#[derive(Debug)]
enum Change {
    Master { gains: [f64; 2], limiter: bool },
    MasterLanes(MixerLanes),
    Strip(usize, StripChange),
    Lane(usize, Option<Arc<Lane>>),
    // None names the track's instrument; Some names a stable insert ID.
    Params(usize, Option<u64>, Option<Arc<[ParamLane]>>),
    EqLanes(usize, u64, Box<[EqLane]>),
    CompLanes(usize, u64, BlockLanes),
    Block(usize, usize, [f64; 6], [f64; 3]),
    Cutoff(usize, usize, Option<Arc<Lane>>),
    Hold(usize, Option<Arc<Lane>>),
    Notes(usize, Arc<Track>),
    Audio(usize, Box<AudioLane>),
    Inserts(usize, InsertEdit),
    Patch(usize, Instrument),
    Layout(Layout),
    Sends(usize, Sends),
    PanLane(usize, Option<Arc<Lane>>),
    ReturnGain(usize, ReturnFader),
    MasterEffects(EffectChain),
    NativeLanes(usize, usize, BlockLanes),
    BusBlock(Option<usize>, usize, BusSettings),
    BusLanes(Option<usize>, usize, BlockLanes),
    BusParams(Option<usize>, usize, Option<Arc<[ParamLane]>>),
    Returns(ReturnLayout),
}

#[derive(Debug)]
struct StripChange {
    pan: Option<Stereo>,
    static_gain: Option<Stereo>,
    base: f32,
}

/// Callback-owned data to be destroyed off the audio thread.
#[derive(Debug)]
pub struct Retired {
    _data: Change,
}

/// An activated processor and bounded scratch, not yet installed on a track.
#[derive(Debug)]
pub struct PreparedHosted(Box<hosted::Hosted>);

impl PreparedHosted {
    /// Activates an assignment before the document or the callback adopts it.
    ///
    /// # Errors
    /// Returns an error if the descriptor cannot be loaded or activated at this rate.
    pub fn new(
        track: &str,
        id: &str,
        rate: u32,
        state: Option<Arc<[u8]>>,
    ) -> Result<Self, CommandError> {
        Ok(Self(Box::new(hosted::Hosted::new(track, id, rate, state)?)))
    }

    /// Returns the control-side state handle for this instance.
    pub fn state_handle(&self) -> ff_clap::StateHandle {
        self.0.state_handle()
    }
}

impl LiveChange {
    /// Installs only the prepared CLAP processors introduced by this edit.
    pub fn prepare_hosted(
        &mut self,
        project: &Project,
        mut prepare: impl FnMut(&Track, &str) -> Option<PreparedHosted>,
    ) {
        match &mut self.0 {
            Change::Patch(index, instrument) => {
                prepare_hosted(instrument, &project.tracks()[*index], &mut prepare);
            }
            Change::Layout(layout) => {
                for (slot, track) in layout.slots.iter_mut().zip(project.tracks()) {
                    if let Some(slot) = slot {
                        prepare_hosted(&mut slot.instrument, track, &mut prepare);
                    }
                }
            }
            _ => {}
        }
    }

    /// Activates only the effect instances this edit cannot take from the running mixer.
    pub fn prepare_live_effects(
        &mut self,
        after: &Project,
        rate: u32,
        prepare: &mut PrepareEffect<'_>,
    ) {
        match &mut self.0 {
            Change::Inserts(index, edit) => {
                edit.prepare_live(&after.tracks()[*index], rate, prepare);
            }
            Change::Layout(layout) => {
                for ((slot, edit), track) in layout
                    .slots
                    .iter_mut()
                    .zip(&mut layout.inserts)
                    .zip(after.tracks())
                {
                    if let Some(slot) = slot {
                        slot.inserts.prepare_live(track, rate, prepare);
                    } else if let Some(edit) = edit {
                        edit.prepare_live(track, rate, prepare);
                    }
                }
            }
            Change::Returns(layout) => {
                for (slot, ret) in layout.slots.iter_mut().zip(after.returns()) {
                    if let Some(slot) = slot {
                        slot.effects.prepare_live(ret.effects(), rate, prepare);
                    }
                }
            }
            Change::MasterEffects(chain) => {
                chain.prepare_live(after.master().effects(), rate, prepare);
            }
            _ => {}
        }
    }

    /// Whether this edit transfers newly prepared track DSP state.
    pub fn replaces_instrument(&self) -> bool {
        matches!(self.0, Change::Patch(..) | Change::Layout(_))
    }

    /// Key of the track whose note schedule this edit replaces, if any.
    pub fn notes_track(&self) -> Option<TrackKey> {
        match &self.0 {
            Change::Notes(_, track) => Some(track.key()),
            _ => None,
        }
    }
}

impl Mixer {
    /// Whether a new audition can start without discarding a previous one.
    pub fn audition_ready(&self) -> bool {
        self.audition.fading.is_none()
            && self
                .audition
                .current
                .as_ref()
                .is_none_or(|voice| !voice.finished)
    }

    /// Starts a prepared audition and fades any current one.
    ///
    /// # Panics
    /// Panics if the mixer is not ready for an audition.
    pub fn audition(&mut self, audition: Audition) {
        assert!(self.audition_ready(), "retire the previous audition first");
        self.audition.fading = self.audition.current.replace(audition).map(|mut source| {
            source.cancel_hits();
            Fading {
                source,
                start: self.frame,
                end: self.frame + self.fade_frames,
            }
        });
    }

    /// Releases audition notes now, leaving their tails to ring.
    pub fn release_audition(&mut self) {
        if let Some(current) = &mut self.audition.current {
            current.release();
        }
        if let Some(fade) = &mut self.audition.fading {
            fade.source.release();
        }
    }

    /// Takes one finished audition for destruction outside the audio callback.
    pub fn retired_audition(&mut self) -> Option<Audition> {
        self.audition
            .fading
            .take_if(|fade| fade.end <= self.frame)
            .map(|fade| fade.source)
            .or_else(|| self.audition.current.take_if(|voice| voice.finished))
    }

    /// Prepares the mixer for an externally clocked live transport.
    pub fn live(project: &Project, rate: u32) -> Self {
        Self::live_with(project, rate, &AudioPool::default())
    }

    /// Prepares a live mixer with PCM already resampled to the device rate.
    pub fn live_with(project: &Project, rate: u32, pool: &AudioPool) -> Self {
        let mut mixer = Self::at_rate(project, rate, None, crate::Scope::Mix, pool, true);
        mixer.telemetry = Some(LiveTelemetry::new());
        for (voice, track) in mixer.tracks.iter_mut().flatten().zip(project.tracks()) {
            voice.init_live(project, track);
        }
        mixer
    }

    /// Installs the initial live CLAP sources, leaving failed tracks silent.
    pub fn prepare_hosted(
        &mut self,
        project: &Project,
        mut prepare: impl FnMut(&Track, &str) -> Option<PreparedHosted>,
    ) {
        for (slot, track) in self.tracks.iter_mut().flatten().zip(project.tracks()) {
            prepare_hosted(&mut slot.instrument, track, &mut prepare);
        }
    }

    /// Activates the project's original live CLAP effects before playback starts.
    pub fn prepare_live_effects(&mut self, project: &Project, prepare: &mut PrepareEffect<'_>) {
        for (slot, track) in self.tracks.iter_mut().flatten().zip(project.tracks()) {
            slot.inserts.prepare_live(track, self.rate, prepare);
        }
        for (slot, ret) in self.returns.iter_mut().flatten().zip(project.returns()) {
            slot.effects.prepare_live(ret.effects(), self.rate, prepare);
        }
        self.master_effects
            .prepare_live(project.master().effects(), self.rate, prepare);
    }

    /// Stops processing before returning live tracks to the session thread.
    pub fn stop_hosted(&mut self) {
        for track in self.tracks.iter_mut().flatten() {
            track.stop_hosted();
        }
    }

    /// Fills hosted source caches before the first frame is mixed. Returns the
    /// number of indivisible samples that exceeded the per-track capacity.
    pub fn refill_hosted(
        &mut self,
        len: usize,
        project_frame: usize,
        time: impl Fn(usize) -> BlockTime,
        at: impl Fn(f64) -> f64,
    ) -> u64 {
        let automation = AutomationFrame {
            project_frame,
            frames_per_beat: self.frames_per_beat,
        };
        self.tracks
            .iter_mut()
            .flatten()
            .filter_map(|track| {
                let live = track.live.as_mut()?;
                let start = self.frame;
                let end = start + len;
                if let Some(fade) = &mut live.fading
                    && start < fade.end
                    && let Instrument::Hosted(hosted) = &mut fade.source
                {
                    hosted.refill(
                        &live.track,
                        &mut Cursor::default(),
                        start..end.min(fade.end),
                        &time,
                        &at,
                        None,
                    );
                }
                let Instrument::Hosted(hosted) = &mut track.instrument else {
                    return None;
                };
                Some(hosted.refill(
                    &live.track,
                    &mut live.next,
                    start..end,
                    &time,
                    &at,
                    Some(automation),
                ))
            })
            .sum()
    }

    /// Updates the project clock scale used to evaluate live lanes.
    pub fn set_live_tempo(&mut self, tempo: f64) {
        self.tempo = tempo;
        self.frames_per_beat = f64::from(self.rate) * (60.0 / tempo);
    }

    /// Plays a keyboard note independently of the project schedule.
    pub fn keyboard(&mut self, track: TrackKey, pitch: u8, velocity: u8) {
        self.release_keyboard(track, Some(pitch));
        let frame = self.frame;
        if velocity > 0
            && let Some(track) = self.live_track(track)
        {
            if let Instrument::Hosted(hosted) = &mut track.instrument {
                hosted.trigger(pitch, velocity, Origin::Keyboard, None);
            } else {
                track
                    .instrument
                    .trigger(NoteOn::keyboard(pitch, velocity, frame), frame);
            }
        }
    }

    /// Releases keyboard voices, including those in a fading patch.
    pub fn release_keyboard(&mut self, track: TrackKey, pitch: Option<u8>) {
        let frame = self.frame;
        if let Some(track) = self.live_track(track) {
            track.instrument.release_keyboard(pitch, frame);
            if let Some(fade) = track.live.as_mut().and_then(|live| live.fading.as_mut()) {
                fade.source.release_keyboard(pitch, frame);
            }
        }
    }

    /// Plays a captured note before its project ID is known.
    pub fn preview_note(
        &mut self,
        track: TrackKey,
        pitch: u8,
        velocity: u8,
        serial: u64,
        end_beat: f64,
        frame_at: impl Fn(f64) -> f64,
    ) {
        let frame = self.frame;
        if let Some(track) = self.live_track(track) {
            let end = frame_index(frame_at(end_beat)).max(frame.saturating_add(1));
            if let Instrument::Hosted(hosted) = &mut track.instrument {
                hosted.trigger(
                    pitch,
                    velocity,
                    Origin::Preview(serial),
                    Some((end, end_beat)),
                );
            } else {
                track.instrument.trigger(
                    NoteOn::preview(pitch, velocity, serial, frame, end, end_beat),
                    frame,
                );
            }
        }
    }

    /// Gives sounding previews their identity and end in the incoming schedule.
    pub fn adopt_previews(
        &mut self,
        change: &LiveChange,
        id: impl Fn(u64) -> Option<u64>,
        frame_at: impl Fn(f64) -> f64,
    ) {
        let frame = self.frame;
        if let Change::Notes(index, notes) = &change.0
            && let Some(track) = self.tracks.get_mut(*index).and_then(Option::as_mut)
            && track.live.is_some()
        {
            let sounding = |serial| {
                notes
                    .latest_sounding_note_number(id(serial)?, |start| {
                        frame_at(start.beats()) <= frame as f64
                    })
                    .filter(|note| !note.clip.muted())
            };
            let end = |beat| frame_index(frame_at(beat));
            track
                .instrument
                .each_graph(|graph| graph.adopt(frame, sounding, end));
            if let Instrument::Hosted(hosted) = &mut track.instrument {
                hosted.adopt(sounding);
            }
        }
    }

    fn live_track(&mut self, key: TrackKey) -> Option<&mut TrackMixer> {
        self.tracks
            .iter_mut()
            .flatten()
            .find(|track| {
                track
                    .live
                    .as_ref()
                    .is_some_and(|live| live.track.key() == key)
            })
            .map(Box::as_mut)
    }

    /// Releases scheduled and preview notes on current and fading instruments.
    /// Stop and seeks during playback also release held keyboard notes.
    pub fn release_live(&mut self, include_keyboard: bool) {
        for track in self.tracks.iter_mut().flatten() {
            if let Some(live) = &mut track.live {
                track.instrument.release_live(self.frame, include_keyboard);
                if let Some(fade) = &mut live.fading {
                    fade.source.release_live(self.frame, include_keyboard);
                }
            }
        }
    }

    /// Repositions the note cursors after a transport jump.
    pub fn position_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in self.tracks.iter_mut().flatten() {
            if let Some(live) = &mut track.live {
                live.position(self.frame, &frame_at);
            }
        }
    }

    /// Jumps directly to the lane value at the next project frame.
    pub fn snap_lanes(&mut self) {
        for track in self.tracks.iter_mut().flatten() {
            if let Some(live) = &mut track.live {
                live.lane_fade = None;
                track.instrument.each_graph(CompiledPatch::snap_cutoffs);
                if let Some(fade) = &mut live.fading {
                    fade.source.each_graph(CompiledPatch::snap_cutoffs);
                }
            }
        }
    }

    /// Starts fades for changed lanes on a newly opened project, without carrying over voices.
    pub fn fade_open_lanes(&mut self, old: &Self, old_frame: usize, changed: &[(usize, usize)]) {
        for &(index, previous) in changed {
            let from = old
                .tracks
                .get(previous)
                .and_then(Option::as_ref)
                .and_then(|track| track.live.as_ref());
            let to = self
                .tracks
                .get_mut(index)
                .and_then(Option::as_mut)
                .and_then(|track| track.live.as_mut());
            if let (Some(from), Some(to)) = (from, to) {
                let gains = from.gains_at(old_frame, old.frames_per_beat, old.frame);
                let source = LaneSource::Open {
                    gains,
                    pan: to.pan.value,
                };
                to.fade_lane(source, self.frame, self.fade_frames);
            }
        }
    }

    /// Repositions audio clips and reseeds plugin automation at a transport jump.
    pub fn restart_live_sources(&mut self, frame: usize) {
        self.master_effects.reset_automation();
        for ret in self.returns.iter_mut().flatten() {
            ret.effects.reset_automation();
        }
        for track in self.tracks.iter_mut().flatten() {
            if let Some(lane) = &mut track.audio {
                lane.restart(frame);
            }
            if let Instrument::Hosted(hosted) = &mut track.instrument {
                hosted.params.reset();
            }
            track.inserts.reset_automation();
        }
    }

    /// Retimes held gates after a tempo change without revisiting consumed notes.
    pub fn retime_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in self
            .tracks
            .iter_mut()
            .flatten()
            .filter(|track| track.live.is_some())
        {
            if let Instrument::Hosted(hosted) = &mut track.instrument {
                hosted.tempo(&frame_at);
            }
            track.instrument.each_graph(|graph| {
                graph.retime(self.frame, |beat| frame_index(frame_at(beat)));
            });
        }
    }

    /// Starts the notes due on the next frame, using a beat-to-frame conversion.
    pub fn schedule_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in self.tracks.iter_mut().flatten() {
            track.schedule(self.frame, &frame_at);
        }
    }

    /// Checks whether another structural edit can begin its fade on this track.
    pub fn ready(&self, change: &LiveChange) -> bool {
        if let Change::Patch(index, _) = change.0 {
            return self
                .tracks
                .get(index)
                .and_then(Option::as_ref)
                .and_then(|track| track.live.as_ref())
                .is_none_or(|live| live.fading.is_none());
        }
        true
    }

    /// Visits tracks whose pending previews no longer address the same instrument.
    pub fn replaced_live_tracks(&self, change: &LiveChange, mut visit: impl FnMut(TrackKey)) {
        for (index, track) in self
            .tracks
            .iter()
            .enumerate()
            .filter_map(|(i, track)| Some((i, track.as_ref()?)))
        {
            let replaced = match &change.0 {
                Change::Patch(slot, next) => {
                    *slot == index
                        && (matches!(track.instrument, Instrument::Hosted(_))
                            || matches!(next, Instrument::Hosted(_)))
                }
                Change::Layout(layout) => !layout.previous.contains(&Some(index)),
                _ => return,
            };
            if replaced && let Some(live) = &track.live {
                visit(live.track.key());
            }
        }
    }

    /// Applies a prepared edit, returning any data displaced immediately.
    pub fn change(
        &mut self,
        change: LiveChange,
        project_frame: usize,
        frame_at: impl Fn(f64) -> f64,
    ) -> Option<Retired> {
        if let Change::Layout(mut layout) = change.0 {
            // Detector indices and source slots must change in the same callback edit.
            for ((slot, previous), inserts) in layout
                .slots
                .iter_mut()
                .zip(&layout.previous)
                .zip(&mut layout.inserts)
            {
                if let Some(previous) = previous {
                    *slot = self.tracks[*previous].take();
                    if let (Some(track), Some(edit)) = (slot, inserts) {
                        track.inserts.replace(edit);
                    }
                } else if let Some(live) = slot.as_mut().and_then(|track| track.live.as_mut()) {
                    live.position(self.frame, &frame_at);
                }
            }
            // Kept tracks have moved; only removed tracks are still in self.tracks.
            for removed in self.tracks.iter_mut().flatten() {
                removed.stop_hosted();
            }
            mem::swap(&mut self.tracks, &mut layout.slots);
            mem::swap(&mut self.sources, &mut layout.sources);
            return Some(Retired {
                _data: Change::Layout(layout),
            });
        }
        if let Change::Master { gains, limiter } = change.0 {
            if let Some(master) = &mut self.master {
                master.change(gains, limiter, self.fade_frames);
            }
            return None;
        }
        let index = match change.0 {
            Change::Returns(layout) => {
                return Some(self.change_return_layout(layout, project_frame));
            }
            Change::MasterLanes(mut lanes) => {
                if let Some(master) = &mut self.master {
                    mem::swap(&mut master.lanes, &mut lanes);
                }
                return Some(Retired {
                    _data: Change::MasterLanes(lanes),
                });
            }
            Change::ReturnGain(index, mut fader) => {
                if let Some(ret) = self.returns.get_mut(index).and_then(Option::as_mut) {
                    ret.swap_fader(&mut fader, self.fade_frames);
                }
                return Some(Retired {
                    _data: Change::ReturnGain(index, fader),
                });
            }
            Change::MasterEffects(mut chain) => {
                chain.carry_state(&mut self.master_effects);
                mem::swap(&mut chain, &mut self.master_effects);
                return Some(Retired {
                    _data: Change::MasterEffects(chain),
                });
            }
            Change::BusBlock(index, block, values) => {
                let (rate, fade) = (self.rate, self.fade_frames);
                if let Some(chain) = self.bus_chain(index) {
                    chain.configure(block, values, rate, fade);
                }
                return None;
            }
            Change::BusLanes(index, stage, mut lanes) => {
                if let Some(chain) = self.bus_chain(index) {
                    chain.replace_native_lanes(stage, &mut lanes);
                }
                return (!lanes.is_empty()).then_some(Retired {
                    _data: Change::BusLanes(index, stage, lanes),
                });
            }
            Change::BusParams(index, stage, mut lanes) => {
                if let Some(chain) = self.bus_chain(index) {
                    chain.replace_params(stage, &mut lanes);
                }
                return lanes.map(|lanes| Retired {
                    _data: Change::BusParams(index, stage, Some(lanes)),
                });
            }
            Change::Strip(index, _)
            | Change::Lane(index, _)
            | Change::PanLane(index, _)
            | Change::Params(index, ..)
            | Change::EqLanes(index, ..)
            | Change::CompLanes(index, ..)
            | Change::Block(index, ..)
            | Change::Cutoff(index, ..)
            | Change::Hold(index, _)
            | Change::NativeLanes(index, ..)
            | Change::Notes(index, _)
            | Change::Audio(index, _)
            | Change::Inserts(index, _)
            | Change::Patch(index, _)
            | Change::Sends(index, _) => index,
            Change::Master { .. } | Change::Layout(_) => unreachable!("global edit applied above"),
        };
        self.change_track(index, change.0, project_frame, frame_at)
    }

    fn bus_chain(&mut self, index: Option<usize>) -> Option<&mut EffectChain> {
        match index {
            None => Some(&mut self.master_effects),
            Some(index) => self
                .returns
                .get_mut(index)?
                .as_mut()
                .map(|ret| &mut ret.effects),
        }
    }

    fn change_return_layout(&mut self, mut layout: ReturnLayout, project_frame: usize) -> Retired {
        for (slot, &previous) in layout.slots.iter_mut().zip(&layout.previous) {
            if let Some(previous) = previous {
                let old = &mut self.returns[previous];
                match (slot.as_mut(), old.as_mut()) {
                    (Some(next), Some(old)) => {
                        next.effects.carry_state(&mut old.effects);
                        mem::swap(&mut next.peak, &mut old.peak);
                        mem::swap(&mut next.chain_input, &mut old.chain_input);
                    }
                    _ => *slot = old.take(),
                }
            }
        }
        let time = AutomationFrame {
            project_frame,
            frames_per_beat: self.frames_per_beat,
        };
        for (track, sends) in self.tracks.iter_mut().zip(&mut layout.sends) {
            if let Some(track) = track {
                sends.remap(
                    &track.sends,
                    layout.previous.iter().copied(),
                    time,
                    self.fade_frames,
                );
                mem::swap(&mut track.sends, sends);
            }
        }
        mem::swap(&mut self.returns, &mut layout.slots);
        Retired {
            _data: Change::Returns(layout),
        }
    }

    fn change_track(
        &mut self,
        index: usize,
        change: Change,
        project_frame: usize,
        frame_at: impl Fn(f64) -> f64,
    ) -> Option<Retired> {
        let Some(track) = self.tracks.get_mut(index).and_then(Option::as_mut) else {
            return Some(Retired { _data: change });
        };
        let Some(live) = &mut track.live else {
            return Some(Retired { _data: change });
        };
        match change {
            Change::Strip(_, strip) => live.change_strip(&strip, self.fade_frames),
            Change::PanLane(_, lane) => {
                let old = mem::replace(&mut track.pan_lane, lane);
                return old.map(|old| Retired {
                    _data: Change::PanLane(index, Some(old)),
                });
            }
            Change::Lane(_, lane) => {
                let from = live.lane_source(project_frame, self.frames_per_beat, self.frame);
                let old = mem::replace(&mut live.lane, lane);
                live.fade_lane(from, self.frame, self.fade_frames);
                return old.map(|lane| Retired {
                    _data: Change::Lane(index, Some(lane)),
                });
            }
            Change::Params(_, insert, mut lanes) => {
                if let Some(insert) = insert {
                    track.inserts.replace_params(insert, &mut lanes);
                } else if let Instrument::Hosted(hosted) = &mut track.instrument {
                    mem::swap(&mut hosted.params.lanes, &mut lanes);
                }
                return lanes.map(|lanes| Retired {
                    _data: Change::Params(index, insert, Some(lanes)),
                });
            }
            Change::Sends(_, mut sends) => {
                let time = AutomationFrame {
                    project_frame,
                    frames_per_beat: self.frames_per_beat,
                };
                sends.remap(&track.sends, (0..).map(Some), time, self.fade_frames);
                mem::swap(&mut track.sends, &mut sends);
                return Some(Retired {
                    _data: Change::Sends(index, sends),
                });
            }
            Change::Block(..) | Change::NativeLanes(..) | Change::Cutoff(..) | Change::Hold(..) => {
                let time = AutomationFrame {
                    project_frame,
                    frames_per_beat: self.frames_per_beat,
                };
                let had_hold = track.instrument.has_hold();
                let retired = change_graph(&mut track.instrument, change, time, self.fade_frames);
                if track.instrument.has_hold() != had_hold {
                    // A running note may have been scheduled with the other rounding policy.
                    track.instrument.each_graph(|graph| {
                        graph.notes(&live.track, self.frame, |beat| frame_index(frame_at(beat)));
                    });
                }
                return retired;
            }
            Change::Notes(_, notes) => {
                let old = mem::replace(&mut live.track, notes);
                live.position(self.frame, &frame_at);
                if let Instrument::Hosted(hosted) = &mut track.instrument {
                    hosted.edit(&live.track, self.frame, &frame_at);
                }
                track.instrument.each_graph(|graph| {
                    graph.notes(&live.track, self.frame, |beat| frame_index(frame_at(beat)));
                });
                return Some(Retired {
                    _data: Change::Notes(index, old),
                });
            }
            Change::Audio(_, lane) => {
                return track.audio.replace(lane).map(|old| Retired {
                    _data: Change::Audio(index, old),
                });
            }
            Change::Inserts(..) | Change::EqLanes(..) | Change::CompLanes(..) => {
                return track.change_inserts(change);
            }
            Change::Patch(_, patch) => {
                if live.fading.is_some() {
                    return Some(Retired {
                        _data: Change::Patch(index, patch),
                    });
                }
                if matches!(track.instrument, Instrument::Hosted(_))
                    || matches!(patch, Instrument::Hosted(_))
                {
                    track.instrument.release_live(self.frame, true);
                    live.position(self.frame, &frame_at);
                }
                live.fading = Some(Fading {
                    source: mem::replace(&mut track.instrument, patch),
                    start: self.frame,
                    end: self.frame + self.fade_frames,
                });
            }
            _ => unreachable!("only track edits reach this method"),
        }
        None
    }

    /// Takes one faded instrument, if present, for destruction on the session thread.
    pub fn retired_patch(&mut self) -> Option<Retired> {
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let Some(live) = track.as_mut().and_then(|track| track.live.as_mut()) else {
                continue;
            };
            if let Some(fade) = live.fading.take_if(|fade| fade.end <= self.frame) {
                return Some(Retired {
                    _data: Change::Patch(index, fade.source),
                });
            }
        }
        None
    }
}

impl LiveSchedule {
    pub(crate) fn mix_fading(
        &mut self,
        frame: usize,
        time: AutomationFrame,
        hold_due: Option<&dyn Fn(f64) -> bool>,
        out: &mut Stereo,
    ) {
        if let Some(fade) = &mut self.fading
            && frame < fade.end
        {
            let gain = fade.gain(frame);
            let [l, r] = fade.source.sample(frame, Some(time), hold_due);
            out[0] += l * gain;
            out[1] += r * gain;
            if frame + 1 == fade.end {
                stop_hosted(&mut fade.source);
            }
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "track gain is applied to f32 samples"
    )]
    pub(crate) fn apply_strip(
        &mut self,
        out: Stereo,
        frame: usize,
        time: AutomationFrame,
        pan: Option<Stereo>,
    ) -> Stereo {
        self.pan.step();
        self.audible.step();
        self.static_gain.step();
        let next = frame + 1;
        if self.lane_fade.as_ref().is_some_and(|fade| next >= fade.end) {
            self.lane_fade = None;
        }
        if let Some(pan) = pan {
            // A pan lane replaces only the pan: keep the fader ramp and lane fades.
            let volume = self.lane_volume(time.project_frame, time.frames_per_beat, next);
            return std::array::from_fn(|channel| {
                (f64::from(out[channel])
                    * f64::from(pan[channel])
                    * volume[channel]
                    * self.audible.value[0]) as f32
            });
        }
        let gains = self.gains_at(time.project_frame, time.frames_per_beat, next);
        std::array::from_fn(|channel| (f64::from(out[channel]) * gains[channel]) as f32)
    }

    fn change_strip(&mut self, strip: &StripChange, fade_frames: usize) {
        if let Some(pan) = strip.pan {
            self.pan.set(pan.map(f64::from), fade_frames);
            self.audible.set(audible_gain(pan), fade_frames);
        }
        if let Some(gain) = strip.static_gain {
            self.static_gain.set(gain.map(f64::from), fade_frames);
        }
        self.base = strip.base;
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "preserve the static mixer's f32 gain rounding before applying it"
    )]
    fn static_gains(&self) -> [f64; 2] {
        self.static_gain.value.map(|gain| f64::from(gain as f32))
    }

    fn lane_source(&self, project_frame: usize, frames_per_beat: f64, frame: usize) -> LaneSource {
        LaneSource::Volume(self.lane_volume(project_frame, frames_per_beat, frame))
    }

    /// The volume before pan, following the fader ramp and any lane fade.
    fn lane_volume(&self, project_frame: usize, frames_per_beat: f64, frame: usize) -> [f64; 2] {
        let target = if let Some(lane) = &self.lane {
            [automated_gain(lane, project_frame, frames_per_beat); 2]
        } else {
            // Start from the combined strip ramp, not the fader's final value.
            let gains = self.static_gains();
            std::array::from_fn(|i| unpan(gains[i], self.pan.value[i], f64::from(self.base)))
        };
        let Some(fade) = self.lane_fade.as_ref().filter(|fade| frame < fade.end) else {
            return target;
        };
        let left = f64::from(fade.gain(frame));
        std::array::from_fn(|i| {
            let source = fade.source.volume(i, self.pan.value[i], target[i]);
            target[i] + (source - target[i]) * left
        })
    }

    fn gains_at(&self, project_frame: usize, frames_per_beat: f64, frame: usize) -> [f64; 2] {
        let target = if let Some(lane) = &self.lane {
            let volume = automated_gain(lane, project_frame, frames_per_beat);
            self.pan.value.map(|pan| pan * volume)
        } else {
            self.static_gains()
        };
        let Some(fade) = self.lane_fade.as_ref().filter(|fade| frame < fade.end) else {
            return target;
        };
        let left = f64::from(fade.gain(frame));
        std::array::from_fn(|i| {
            // Both sides of a lane edit follow the running pan and mute ramps.
            let source = fade.source.gain(i, self.pan.value[i]);
            target[i] + (source - target[i]) * left
        })
    }

    fn fade_lane(&mut self, source: LaneSource, frame: usize, fade_frames: usize) {
        self.lane_fade = Some(Fading {
            source,
            start: frame,
            end: frame + fade_frames,
        });
    }

    fn position(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        self.next = self
            .track
            .seek(|start| frame_at(start.beats()) < frame as f64);
    }
}

impl TrackMixer {
    fn change_inserts(&mut self, mut change: Change) -> Option<Retired> {
        match &mut change {
            Change::Inserts(_, edit) => self.inserts.replace(edit),
            Change::CompLanes(_, insert, lanes) => {
                self.inserts.replace_compressor_lanes(*insert, lanes);
                if lanes.is_empty() {
                    return None;
                }
            }
            Change::EqLanes(_, insert, lanes) => {
                self.inserts.replace_eq_lanes(*insert, lanes);
                if lanes.is_empty() {
                    return None;
                }
            }
            _ => unreachable!("only insert edits reach this method"),
        }
        Some(Retired { _data: change })
    }

    fn init_live(&mut self, project: &Project, track: &Arc<Track>) {
        self.pan_lane = mixer_lane(ControlOwner::Track(track), "pan")
            .cloned()
            .map(Arc::new);
        let pan = audible_pan(project, track);
        let base = base_gain(track);
        self.live = Some(LiveSchedule {
            track: Arc::clone(track),
            next: track.seek(|_| false),
            pan: Ramp::new(pan.map(f64::from)),
            audible: Ramp::new(audible_gain(pan)),
            static_gain: Ramp::new(pan.map(|gain| f64::from(gain * base))),
            base,
            lane: prepared_lane(track),
            lane_fade: None,
            fading: None,
        });
    }

    fn schedule(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        let Some(live) = &mut self.live else { return };
        if matches!(self.instrument, Instrument::Hosted(_)) {
            return;
        }
        let has_hold = self.instrument.has_hold();
        while let Some(note) = live.track.sounding(live.next) {
            if frame_at(note.start.beats()) > frame as f64 {
                break;
            }
            live.next = live.track.after(live.next);
            // A tempo edit can round a previously due onset to an earlier frame.
            self.instrument
                .trigger(note_on(note, frame, has_hold, &frame_at), frame);
        }
    }
}

fn prepare_hosted(
    instrument: &mut Instrument,
    track: &Track,
    prepare: &mut impl FnMut(&Track, &str) -> Option<PreparedHosted>,
) {
    if let Some(id) = track.clap_id()
        && let Some(PreparedHosted(mut hosted)) = prepare(track, id)
    {
        hosted.params.lanes = prepare_params(track, None);
        *instrument = Instrument::Hosted(hosted);
    }
}

impl TrackMixer {
    fn stop_hosted(&mut self) {
        stop_hosted(&mut self.instrument);
        if let Some(fade) = self.live.as_mut().and_then(|live| live.fading.as_mut()) {
            stop_hosted(&mut fade.source);
        }
    }
}

fn stop_hosted(instrument: &mut Instrument) {
    if let Instrument::Hosted(hosted) = instrument {
        hosted.stop();
    }
}

fn master_changes(old_master: &Master, master: &Master, rate: u32, mut send: impl FnMut(Change)) {
    let gains = master_gains(master);
    if master_gains(old_master).map(f64::to_bits) != gains.map(f64::to_bits)
        || old_master.limiter != master.limiter
    {
        send(Change::Master {
            gains,
            limiter: master.limiter,
        });
    }
    let owner = ControlOwner::Master(master);
    let old_owner = ControlOwner::Master(old_master);
    if ["volume", "limiter.gain"]
        .into_iter()
        .any(|target| mixer_lane(owner, target) != mixer_lane(old_owner, target))
    {
        send(Change::MasterLanes(mixer_lanes(owner, "limiter.gain")));
    }
    if same_bus_effects(old_master.effects(), master.effects()) {
        bus_block_changes(
            None,
            old_master.effects(),
            master.effects(),
            (old_owner, owner),
            rate,
            &mut send,
        );
        bus_param_changes(
            None,
            ControlOwner::Master(old_master),
            owner,
            master.effects(),
            send,
        );
    } else {
        send(Change::MasterEffects(EffectChain::compile(
            owner,
            Some(old_master.effects()),
            rate,
        )));
    }
}

/// Compiles only changes between two snapshots, keeping unaffected tracks and voices in place.
pub fn live_changes(
    before: &Project,
    after: &Project,
    rate: u32,
    pools: (&AudioPool, &AudioPool),
) -> Vec<LiveChange> {
    let (old_pool, pool) = pools;
    let tempo = after.tempo();
    let retimed = before.tempo().to_bits() != after.tempo().to_bits();
    let mut changes = Vec::new();
    let mut send = |message| changes.push(LiveChange(message));
    master_changes(before.master(), after.master(), rate, &mut send);
    let previous: Vec<_> = previous_tracks(before, after).collect();
    let tracks_changed = layout_changed(&previous, before.tracks().len());
    if tracks_changed {
        let slots = after
            .tracks()
            .iter()
            .zip(&previous)
            .map(|(track, old)| {
                if old.is_some() {
                    return None;
                }
                let mut mixer =
                    TrackMixer::compile(after, track, rate, None, [0.0; 2], pool, Schedule::Live);
                mixer.inserts = InsertChain::compile(after, track, rate);
                // The return layout edit, if any, remaps from these slots.
                mixer.sends = Sends::new(track, before.returns(), track);
                mixer.init_live(after, track);
                Some(Box::new(mixer))
            })
            .collect();
        send(Change::Layout(Layout {
            slots,
            previous: previous.clone(),
            sources: vec![[0.0; 2]; after.tracks().len()],
            inserts: after
                .tracks()
                .iter()
                .zip(&previous)
                .map(|(track, old)| {
                    let old = &before.tracks()[(*old)?];
                    (!old.inserts().is_empty() || !track.inserts().is_empty())
                        .then(|| InsertChain::prepare(after, track, old, rate))
                })
                .collect(),
        }));
    }
    let returns_changed = return_changes(before, after, &previous, rate, &mut send);
    let strip_changed = strips_changed(before, after, &previous);
    for (index, (track, old)) in after.tracks().iter().zip(previous).enumerate() {
        let Some(old) = old.map(|i| &before.tracks()[i]) else {
            continue;
        };
        if (strip_changed || track.volume_db().to_bits() != old.volume_db().to_bits())
            && let Some(strip) = strip_change(before, after, old, track)
        {
            send(Change::Strip(index, strip));
        }
        if lane_changed(old, track) {
            send(Change::Lane(index, prepared_lane(track)));
        }
        let pan = mixer_lane(ControlOwner::Track(track), "pan");
        if pan != mixer_lane(ControlOwner::Track(old), "pan") {
            send(Change::PanLane(index, pan.cloned().map(Arc::new)));
        }
        if !returns_changed
            && !after.returns().is_empty()
            && !Arc::ptr_eq(track, old)
            && (track.sends() != old.sends() || track.automation() != old.automation())
        {
            let sends = Sends::new(track, after.returns(), old);
            if sends.changed() {
                send(Change::Sends(index, sends));
            }
        }
        if !tracks_changed {
            insert_changes(after, old, track, index, rate, &mut send);
        }
        param_changes(old, track, index, &mut send);
        if track.kind() == TrackKind::Audio {
            if retimed || track.clips() != old.clips() || pool.changed(old_pool, track, tempo) {
                send(Change::Audio(
                    index,
                    Box::new(AudioLane::new(track, tempo, rate, None, pool)),
                ));
            }
            continue;
        }
        if !Arc::ptr_eq(track, old) && track.clips() != old.clips() {
            send(Change::Notes(index, Arc::clone(track)));
        }
        instrument_changes((before, old), (after, track), index, rate, pools, &mut send);
    }
    changes
}

/// Finds audible tracks in the opened project whose lane changed.
///
/// An old gain could otherwise bypass the new project's mute or solo.
pub fn open_lane_fades(before: &Project, after: &Project) -> Vec<(usize, usize)> {
    after
        .tracks()
        .iter()
        .enumerate()
        .filter_map(|(index, track)| {
            // An open resets the mixer and track identities. Only the fade uses saved IDs.
            let old = before
                .tracks()
                .iter()
                .position(|old| old.id() == track.id() && old.kind() == track.kind())?;
            (lane_changed(&before.tracks()[old], track) && after.audible(track))
                .then_some((index, old))
        })
        .collect()
}

fn previous_tracks<'a>(
    before: &'a Project,
    after: &'a Project,
) -> impl Iterator<Item = Option<usize>> + 'a {
    after.tracks().iter().map(|track| {
        before
            .tracks()
            .iter()
            .position(|old| old.key() == track.key())
    })
}

fn param_changes(
    old: &Arc<Track>,
    track: &Arc<Track>,
    index: usize,
    send: &mut impl FnMut(Change),
) {
    if Arc::ptr_eq(track, old) {
        return;
    }
    if old.same_clap_assignment(track)
        && resolved_params(old, None).ne(resolved_params(track, None))
    {
        send(Change::Params(index, None, prepare_params(track, None)));
    }
    // New assignments already get their lanes when compiled. Send updates only
    // to retained processors, after the chain edit has carried them forward.
    for insert in track.inserts() {
        let owner = Some(insert.id());
        if old
            .inserts()
            .iter()
            .any(|old| old.id() == insert.id() && same_clap_assignment(insert, old))
            && resolved_params(old, owner).ne(resolved_params(track, owner))
        {
            send(Change::Params(
                index,
                Some(insert_number(insert)),
                prepare_params(track, owner),
            ));
        }
    }
}

fn insert_changes(
    project: &Project,
    old: &Arc<Track>,
    track: &Arc<Track>,
    index: usize,
    rate: u32,
    send: &mut impl FnMut(Change),
) {
    if inserts_changed(track, old) {
        send(Change::Inserts(
            index,
            InsertChain::prepare(project, track, old, rate),
        ));
        return;
    }
    if Arc::ptr_eq(track, old) || track.automation() == old.automation() {
        return;
    }
    for insert in track.inserts() {
        if matches!(insert.effect(), ff_core::InsertEffect::Compressor { .. })
            && compressor_lanes(old, insert.id()).ne(compressor_lanes(track, insert.id()))
        {
            send(Change::CompLanes(
                index,
                insert_number(insert),
                BlockLanes::prepare(compressor_lanes(track, insert.id())),
            ));
        }
        if enabled_eq_lanes(old, insert).ne(enabled_eq_lanes(track, insert)) {
            send(Change::EqLanes(
                index,
                insert_number(insert),
                prepare_eq_lanes(track, insert),
            ));
        }
    }
}

fn inserts_changed(track: &Arc<Track>, old: &Arc<Track>) -> bool {
    !Arc::ptr_eq(track, old)
        && (track.inserts() != old.inserts()
            || track
                .inserts()
                .iter()
                .zip(old.inserts())
                .any(|(insert, old)| {
                    matches!(insert.effect(), ff_core::InsertEffect::Clap(_))
                        && !same_clap_assignment(insert, old)
                }))
}

fn lane_changed(old: &Arc<Track>, track: &Arc<Track>) -> bool {
    !Arc::ptr_eq(old, track) && volume_lane(old) != volume_lane(track)
}

fn prepared_lane(track: &Track) -> Option<Arc<Lane>> {
    volume_lane(track).map(|lane| Arc::new(lane.clone()))
}

fn instrument_changes(
    (before, old): (&Project, &Track),
    (after, track): (&Project, &Track),
    index: usize,
    rate: u32,
    pools: (&AudioPool, &AudioPool),
    mut send: impl FnMut(Change),
) {
    let (old_pool, pool) = pools;
    if old.same_clap_assignment(track) {
        return;
    }
    let old_sound = before.track_sound(old);
    let sound = after.track_sound(track);
    let a = old_sound.and_then(CatalogEntry::patch);
    let b = sound.and_then(CatalogEntry::patch);
    match (a, b) {
        (Some(a), Some(b))
            if old_sound.map(|entry| entry.id) == sound.map(|entry| entry.id)
                && (a == b
                    || (a.cables() == b.cables() && same_blocks(a.blocks(), b.blocks())))
                && a.blocks().iter().zip(b.blocks()).all(|(a, b)| {
                    same_osc_unison(a, b)
                        && a.sample() == b.sample()
                        && b.sample()
                            .is_none_or(|file| !pool.reference_changed(old_pool, file))
                }) =>
        {
            let hold = hold_lane(track);
            if hold != hold_lane(old) {
                send(Change::Hold(index, hold.cloned().map(Arc::new)));
            }
            for (block, (a, b)) in a.blocks().iter().zip(b.blocks()).enumerate() {
                if a != b {
                    let values = if b.kind().spec().scope == "track" {
                        let [a, b, c, d] = Effect::settings(b, rate);
                        [a, b, c, d, 0.0, 0.0]
                    } else {
                        BlockDsp::at_rate(b, rate, None).settings()
                    };
                    send(Change::Block(index, block, values, osc_pitch(b)));
                }
                let owners = (ControlOwner::Track(old), ControlOwner::Track(track));
                if owners.0.lanes() != owners.1.lanes()
                    && block_lanes(owners.0, a).ne(block_lanes(owners.1, b))
                {
                    send(Change::NativeLanes(
                        index,
                        block,
                        BlockLanes::new(owners.1, b),
                    ));
                }
                let lane = cutoff_lane(track, b);
                if lane != cutoff_lane(old, a) {
                    send(Change::Cutoff(
                        index,
                        block,
                        lane.map(|lane| Arc::new(lane.clone())),
                    ));
                }
            }
        }
        (None, None)
            if old_sound
                .zip(sound)
                .is_some_and(|(a, b)| unchanged_kit((before, a), (after, b), pools)) => {}
        _ => send(Change::Patch(
            index,
            Instrument::compile(after, track, rate, pool),
        )),
    }
}

fn unchanged_kit(
    (before, a): (&Project, CatalogEntry<'_>),
    (after, b): (&Project, CatalogEntry<'_>),
    (old_pool, pool): (&AudioPool, &AudioPool),
) -> bool {
    let (CatalogPayload::Kit(old_kit), CatalogPayload::Kit(kit)) = (a.payload, b.payload) else {
        return false;
    };
    a.id == b.id
        && old_kit == kit
        && kit.pads().iter().all(|pad| {
            let (Some((old_origin, old_patch)), Some((origin, patch))) = (
                pad_source(before, a.id.origin, pad),
                pad_source(after, b.id.origin, pad),
            ) else {
                return false;
            };
            old_origin == origin
                && (std::ptr::eq(old_patch, patch) || old_patch == patch)
                && patch
                    .blocks()
                    .iter()
                    .filter_map(Block::sample)
                    .all(|file| !pool.reference_changed(old_pool, file))
        })
}

fn pad_source<'a>(
    project: &'a Project,
    origin: CatalogOrigin,
    pad: &Pad,
) -> Option<(CatalogOrigin, &'a Patch)> {
    let (patch, id) = project.resolve_pad(origin, pad).ok()?;
    Some((id.origin, patch))
}

fn layout_changed(previous: &[Option<usize>], old_len: usize) -> bool {
    previous.len() != old_len || previous.iter().enumerate().any(|(i, old)| *old != Some(i))
}

fn same_blocks(before: &[Block], after: &[Block]) -> bool {
    before.len() == after.len()
        && before
            .iter()
            .zip(after)
            .all(|(a, b)| a.id() == b.id() && a.kind() == b.kind())
}

fn same_bus_effects(before: &[ReturnEffect], after: &[ReturnEffect]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(a, b)| {
            a.id() == b.id()
                && a.bypassed() == b.bypassed()
                && match (a.clap(), b.clap()) {
                    (Some(a), Some(b)) => a.same_assignment(b),
                    _ => a.block().map(Block::kind) == b.block().map(Block::kind),
                }
        })
}

fn return_changes(
    before: &Project,
    after: &Project,
    previous_tracks: &[Option<usize>],
    rate: u32,
    mut send: impl FnMut(Change),
) -> bool {
    let previous: Vec<_> = after
        .returns()
        .iter()
        .map(|ret| before.returns().iter().position(|old| old.id() == ret.id()))
        .collect();
    let keep: Vec<_> = after
        .returns()
        .iter()
        .zip(&previous)
        .map(|(ret, &old)| {
            old.filter(|&i| same_bus_effects(before.returns()[i].effects(), ret.effects()))
        })
        .collect();
    let changed = layout_changed(&keep, before.returns().len());
    if changed {
        send(Change::Returns(ReturnLayout {
            slots: after
                .returns()
                .iter()
                .zip(&keep)
                .zip(&previous)
                .map(|((ret, keep), old)| {
                    keep.is_none().then(|| {
                        ReturnMixer::for_layout(
                            ret,
                            old.map(|i| before.returns()[i].as_ref()),
                            rate,
                        )
                    })
                })
                .collect(),
            previous,
            sends: after
                .tracks()
                .iter()
                .zip(previous_tracks)
                .map(|(track, previous)| {
                    let old = previous.map_or(track, |i| &before.tracks()[i]);
                    Sends::new(track, after.returns(), old)
                })
                .collect(),
        }));
    }
    for (index, (ret, old)) in after.returns().iter().zip(keep).enumerate() {
        let Some(old) = old.map(|i| &before.returns()[i]) else {
            continue;
        };
        if ret.volume_db().to_bits() != old.volume_db().to_bits()
            || ret.pan().to_bits() != old.pan().to_bits()
            || ret.muted() != old.muted()
            || ["volume", "pan"].into_iter().any(|id| {
                mixer_lane(ControlOwner::Return(ret), id)
                    != mixer_lane(ControlOwner::Return(old), id)
            })
        {
            send(Change::ReturnGain(index, ReturnFader::new(ret)));
        }
        bus_block_changes(
            Some(index),
            old.effects(),
            ret.effects(),
            (ControlOwner::Return(old), ControlOwner::Return(ret)),
            rate,
            &mut send,
        );
        bus_param_changes(
            Some(index),
            ControlOwner::Return(old),
            ControlOwner::Return(ret),
            ret.effects(),
            &mut send,
        );
    }
    changed
}

fn bus_param_changes(
    index: Option<usize>,
    before: ControlOwner<'_>,
    after: ControlOwner<'_>,
    effects: &[ReturnEffect],
    mut send: impl FnMut(Change),
) {
    if before.lanes() == after.lanes() {
        return;
    }
    for (stage, effect) in effects
        .iter()
        .enumerate()
        .filter(|(_, effect)| effect.clap().is_some())
    {
        let id = Some(effect.id());
        if owner_params(before, id).ne(owner_params(after, id)) {
            send(Change::BusParams(
                index,
                stage,
                prepare_owner_params(after, id),
            ));
        }
    }
}

fn bus_block_changes(
    index: Option<usize>,
    before: &[ReturnEffect],
    after: &[ReturnEffect],
    owners: (ControlOwner<'_>, ControlOwner<'_>),
    rate: u32,
    mut send: impl FnMut(Change),
) {
    for (stage, (a, b)) in before.iter().zip(after).enumerate() {
        let (Some(a), Some(block)) = (a.block(), b.block()) else {
            continue;
        };
        if a != block && !b.bypassed() {
            send(Change::BusBlock(
                index,
                stage,
                BusSettings::new(block, rate),
            ));
        }
        if owners.0.lanes() != owners.1.lanes()
            && block_lanes(owners.0, a).ne(block_lanes(owners.1, block))
        {
            send(Change::BusLanes(
                index,
                stage,
                BlockLanes::new(owners.1, block),
            ));
        }
    }
}

fn strip_change(
    before: &Project,
    after: &Project,
    old: &Track,
    new: &Track,
) -> Option<StripChange> {
    let pan = audible_pan(after, new);
    let old_pan = audible_pan(before, old);
    let base = base_gain(new);
    let old_base = base_gain(old);
    let static_gain = pan.map(|gain| gain * base);
    let old_static = old_pan.map(|gain| gain * old_base);
    let change = StripChange {
        pan: (pan.map(f32::to_bits) != old_pan.map(f32::to_bits)).then_some(pan),
        static_gain: (static_gain.map(f32::to_bits) != old_static.map(f32::to_bits))
            .then_some(static_gain),
        base,
    };
    (change.pan.is_some() || change.static_gain.is_some() || base.to_bits() != old_base.to_bits())
        .then_some(change)
}

/// Applies a block edit to a plain instrument, returning any replaced lanes for the session thread.
fn change_graph(
    instrument: &mut Instrument,
    change: Change,
    time: AutomationFrame,
    fade_frames: usize,
) -> Option<Retired> {
    let Instrument::Plain(graph) = instrument else {
        return Some(Retired { _data: change });
    };
    match change {
        Change::Block(_, block, values, pitch) => {
            graph.configure(block, values, pitch, fade_frames);
            None
        }
        Change::NativeLanes(index, block, mut lanes) => {
            graph.change_block_lanes(block, &mut lanes);
            (!lanes.is_empty()).then_some(Retired {
                _data: Change::NativeLanes(index, block, lanes),
            })
        }
        Change::Cutoff(index, block, mut lane) => {
            graph.change_cutoff(block, &mut lane, time, fade_frames);
            lane.map(|lane| Retired {
                _data: Change::Cutoff(index, block, Some(lane)),
            })
        }
        Change::Hold(index, lane) => mem::replace(&mut graph.hold, lane).map(|lane| Retired {
            _data: Change::Hold(index, Some(lane)),
        }),
        _ => unreachable!("only native graph edits reach this function"),
    }
}

/// One while a pan lane may play the track, zero for a muted or unsoloed track.
fn audible_gain(pan: Stereo) -> [f64; 1] {
    [f64::from(pan.iter().any(|gain| *gain > 0.0))]
}

fn audible_pan(project: &Project, track: &Track) -> Stereo {
    if project.audible(track) {
        pan_gains(track.pan())
    } else {
        [0.0; 2]
    }
}

fn strips_changed(before: &Project, after: &Project, previous: &[Option<usize>]) -> bool {
    // Adding or removing a solo can also affect tracks that were not edited.
    before.any_soloed() != after.any_soloed()
        || after.tracks().iter().zip(previous).any(|(track, old)| {
            old.is_some_and(|i| {
                let old = &before.tracks()[i];
                track.muted() != old.muted()
                    || track.soloed() != old.soloed()
                    || track.pan().to_bits() != old.pan().to_bits()
            })
        })
}

fn note_on(
    note: Sounding<'_>,
    frame: usize,
    has_hold: bool,
    frame_at: impl Fn(f64) -> f64,
) -> NoteOn {
    let end_beat = end_beat(note, has_hold);
    let mut event = NoteOn::new(note, frame, frame_index(frame_at(end_beat)).max(frame));
    event.end_beat = Some(end_beat);
    event
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the clock rounds ahead of conversion; past frames saturate to zero"
)]
fn frame_index(frame: f64) -> usize {
    frame as usize
}
