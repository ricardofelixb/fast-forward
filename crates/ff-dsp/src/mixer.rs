use std::{mem, sync::Arc};

use ff_core::{Cursor, Patch, Project, Sounding, Track};

use crate::{
    CompiledPatch, Mixer, TrackMixer,
    blocks::BlockDsp,
    effects::{Effect, QUIET, Stereo},
    frames, graph,
    master::volume_gain,
    ramp::Ramp,
    strip::strip_gains,
    voice::{NoteOn, end_beat},
};

#[derive(Debug)]
pub(crate) struct LiveSchedule {
    track: Arc<Track>,
    next: Cursor,
    gain: Ramp<2>,
    fading: Option<Fading<Box<CompiledPatch>>>,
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

/// A compiled patch with one note, prepared outside the audio callback.
#[derive(Debug)]
pub struct Audition {
    patch: Box<CompiledPatch>,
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
        let mut patch = Box::new(graph::build(Some(patch), rate));
        patch.start(0, NoteOn::keyboard(pitch, velocity, 0));
        Self {
            patch,
            length: length.max(1),
            gain,
            elapsed: 0,
            quiet_frames: frames(0.1, rate).max(1),
            quiet: 0,
            finished: false,
        }
    }

    fn release(&mut self) {
        self.length = self.length.min(self.elapsed);
    }

    fn sample(&mut self) -> Stereo {
        if self.finished {
            return [0.0; 2];
        }
        if self.elapsed == self.length {
            self.patch.release_keyboard(None, self.elapsed);
        }
        let out = self
            .patch
            .sample(self.elapsed)
            .map(|sample| sample * self.gain);
        if self.elapsed >= self.length {
            if out.iter().all(|sample| sample.abs() < QUIET) {
                self.quiet += 1;
            } else {
                self.quiet = 0;
            }
            self.finished = self.quiet >= self.quiet_frames
                && self.patch.voices_free(self.elapsed)
                && !self.patch.pending();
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
}

/// An edit prepared on the session thread before it reaches the mixer.
#[derive(Debug)]
pub struct LiveChange(Change);

#[derive(Debug)]
enum Change {
    Master { gain: f32, limiter: bool },
    Gain(usize, Stereo),
    Block(usize, usize, [f64; 6]),
    Notes(usize, Arc<Track>),
    Patch(usize, Box<CompiledPatch>),
    Layout(Layout),
}

/// Callback-owned data to be destroyed off the audio thread.
#[derive(Debug)]
pub struct Retired {
    _data: Change,
}

impl LiveChange {
    /// ID of the track whose note schedule this edit replaces, if any.
    pub fn notes_track(&self) -> Option<&str> {
        match &self.0 {
            Change::Notes(_, track) => Some(track.id()),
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
        self.audition.fading = self
            .audition
            .current
            .replace(audition)
            .map(|source| Fading {
                source,
                start: self.frame,
                end: self.frame + self.fade_frames,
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
        let mut mixer = Self::at_rate(project, rate, Some(0.0), None);
        for (voice, track) in mixer.tracks.iter_mut().flatten().zip(project.tracks()) {
            voice.init_live(track);
        }
        mixer
    }

    /// Plays a keyboard note independently of the project schedule.
    pub fn keyboard(&mut self, track: &str, pitch: u8, velocity: u8) {
        self.release_keyboard(track, Some(pitch));
        let frame = self.frame;
        if velocity > 0
            && let Some(track) = self.live_track(|id| id == track)
        {
            track
                .patch
                .trigger(NoteOn::keyboard(pitch, velocity, frame), frame);
        }
    }

    /// Releases keyboard voices, including those in a fading patch.
    pub fn release_keyboard(&mut self, track: &str, pitch: Option<u8>) {
        let frame = self.frame;
        if let Some(track) = self.live_track(|id| id == track) {
            track.patch.release_keyboard(pitch, frame);
            if let Some(fade) = track.live.as_mut().and_then(|live| live.fading.as_mut()) {
                fade.source.release_keyboard(pitch, frame);
            }
        }
    }

    /// Plays a captured note before its project ID is known.
    pub fn preview_note(
        &mut self,
        track_matches: impl Fn(&str) -> bool,
        pitch: u8,
        velocity: u8,
        serial: u64,
        end_beat: f64,
        frame_at: impl Fn(f64) -> f64,
    ) {
        let frame = self.frame;
        if let Some(track) = self.live_track(track_matches) {
            let end = frame_index(frame_at(end_beat)).max(frame.saturating_add(1));
            track.patch.trigger(
                NoteOn::preview(pitch, velocity, serial, frame, end, end_beat),
                frame,
            );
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
        {
            let sounding = |serial| {
                notes.latest_sounding_note_number(id(serial)?, |start| {
                    frame_at(start.beats()) <= frame as f64
                })
            };
            let end = |beat| frame_index(frame_at(beat));
            track.patch.adopt(frame, sounding, end);
            if let Some(fade) = track.live.as_mut().and_then(|live| live.fading.as_mut()) {
                fade.source.adopt(frame, sounding, end);
            }
        }
    }

    fn live_track(&mut self, matches: impl Fn(&str) -> bool) -> Option<&mut TrackMixer> {
        self.tracks
            .iter_mut()
            .flatten()
            .find(|track| {
                track
                    .live
                    .as_ref()
                    .is_some_and(|live| matches(live.track.id()))
            })
            .map(Box::as_mut)
    }

    /// Releases scheduled notes before a stop or playhead jump.
    pub fn release_live(&mut self) {
        for track in self.tracks.iter_mut().flatten() {
            track.patch.release(self.frame);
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

    /// Retimes held gates after a tempo change without revisiting consumed notes.
    pub fn retime_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in self.tracks.iter_mut().flatten() {
            track
                .patch
                .retime(self.frame, |beat| frame_index(frame_at(beat)));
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

    /// Applies a prepared edit, returning any data displaced immediately.
    pub fn change(&mut self, change: LiveChange, frame_at: impl Fn(f64) -> f64) -> Option<Retired> {
        if let Change::Layout(mut layout) = change.0 {
            for (slot, previous) in layout.slots.iter_mut().zip(&layout.previous) {
                if let Some(previous) = previous {
                    *slot = self.tracks[*previous].take();
                } else if let Some(live) = slot.as_mut().and_then(|track| track.live.as_mut()) {
                    live.position(self.frame, &frame_at);
                }
            }
            mem::swap(&mut self.tracks, &mut layout.slots);
            return Some(Retired {
                _data: Change::Layout(layout),
            });
        }
        if let Change::Master { gain, limiter } = change.0 {
            if let Some(master) = &mut self.master {
                master.change(gain, limiter, self.fade_frames);
            }
            return None;
        }
        let index = match &change.0 {
            Change::Gain(index, _)
            | Change::Block(index, ..)
            | Change::Notes(index, _)
            | Change::Patch(index, _) => *index,
            Change::Master { .. } | Change::Layout(_) => unreachable!("global edit applied above"),
        };
        let Some(track) = self.tracks.get_mut(index).and_then(Option::as_mut) else {
            return Some(Retired { _data: change.0 });
        };
        let Some(live) = &mut track.live else {
            return Some(Retired { _data: change.0 });
        };
        match change.0 {
            Change::Gain(_, gain) => live.gain.set(gain.map(f64::from), self.fade_frames),
            Change::Block(_, block, values) => {
                track.patch.configure(block, values, self.fade_frames);
            }
            Change::Notes(_, notes) => {
                let old = mem::replace(&mut live.track, notes);
                live.position(self.frame, &frame_at);
                track
                    .patch
                    .notes(&live.track, self.frame, |beat| frame_index(frame_at(beat)));
                return Some(Retired {
                    _data: Change::Notes(index, old),
                });
            }
            Change::Patch(_, patch) => {
                if live.fading.is_some() {
                    return Some(Retired {
                        _data: Change::Patch(index, patch),
                    });
                }
                live.fading = Some(Fading {
                    source: mem::replace(&mut track.patch, patch),
                    start: self.frame,
                    end: self.frame + self.fade_frames,
                });
            }
            Change::Master { .. } | Change::Layout(_) => unreachable!("global edit applied above"),
        }
        None
    }

    /// Takes one faded patch, if present, for destruction on the session thread.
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
    fn position(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        self.next = self
            .track
            .seek(|start| frame_at(start.beats()) < frame as f64);
    }
}

impl TrackMixer {
    fn init_live(&mut self, track: &Arc<Track>) {
        self.live = Some(LiveSchedule {
            track: Arc::clone(track),
            next: track.seek(|_| false),
            gain: Ramp::new(self.gain.map(f64::from)),
            fading: None,
        });
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "track gain is applied to f32 samples"
    )]
    pub(crate) fn sample_live(&mut self, frame: usize) -> Stereo {
        let live = self.live.as_mut().expect("live track has a schedule");
        if let Some(gain) = live.gain.step() {
            self.gain = gain.map(|value| value as f32);
        }
        let [mut l, mut r] = self.patch.sample(frame);
        if let Some(fade) = &mut live.fading
            && frame < fade.end
        {
            let gain = fade.gain(frame);
            let [a, b] = fade.source.sample(frame);
            l += a * gain;
            r += b * gain;
        }
        [l * self.gain[0], r * self.gain[1]]
    }

    fn schedule(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        let Some(live) = &mut self.live else { return };
        while let Some(note) = live.track.sounding(live.next) {
            if frame_at(note.start.beats()) > frame as f64 {
                break;
            }
            live.next = live.track.after(live.next);
            // A tempo edit can round a previously due onset to an earlier frame.
            self.patch.trigger(note_on(note, frame, &frame_at), frame);
        }
    }
}

/// Compiles only changes between two snapshots, keeping unaffected tracks and voices in place.
pub fn live_changes(before: &Project, after: &Project, rate: u32) -> Vec<LiveChange> {
    let mut changes = Vec::new();
    let mut send = |message| changes.push(LiveChange(message));
    if before.master() != after.master() {
        send(Change::Master {
            gain: volume_gain(after.master().volume_db),
            limiter: after.master().limiter,
        });
    }
    let previous: Vec<_> = after
        .tracks()
        .iter()
        .map(|track| {
            before
                .tracks()
                .iter()
                .position(|old| old.id() == track.id())
        })
        .collect();
    if previous.len() != before.tracks().len()
        || previous.iter().enumerate().any(|(i, old)| *old != Some(i))
    {
        let slots = after
            .tracks()
            .iter()
            .zip(&previous)
            .map(|(track, old)| {
                if old.is_some() {
                    return None;
                }
                let mut mixer = TrackMixer::new(
                    track,
                    after.patch(track.patch()).ok(),
                    60.0 / after.tempo(),
                    rate,
                    Some(0.0),
                    strip_gains(after, track, false),
                );
                mixer.init_live(track);
                Some(Box::new(mixer))
            })
            .collect();
        send(Change::Layout(Layout {
            slots,
            previous: previous.clone(),
        }));
    }
    // A solo can change the gain of tracks that were not edited. This also
    // covers removing the last soloed track in a layout change.
    let strip_changed = before.any_soloed() != after.any_soloed()
        || after.tracks().iter().zip(&previous).any(|(track, old)| {
            old.is_some_and(|i| {
                let old = &before.tracks()[i];
                track.muted() != old.muted()
                    || track.soloed() != old.soloed()
                    || track.volume_db().to_bits() != old.volume_db().to_bits()
                    || track.pan().to_bits() != old.pan().to_bits()
            })
        });
    for (index, (track, old)) in after.tracks().iter().zip(previous).enumerate() {
        let Some(old) = old.map(|i| &before.tracks()[i]) else {
            continue;
        };
        if strip_changed {
            let gain = strip_gains(after, track, false);
            if gain.map(f32::to_bits) != strip_gains(before, old, false).map(f32::to_bits) {
                send(Change::Gain(index, gain));
            }
        }
        if !Arc::ptr_eq(track, old) && track.clips() != old.clips() {
            send(Change::Notes(index, Arc::clone(track)));
        }
        let a = before.patch(old.patch()).ok();
        let b = after.patch(track.patch()).ok();
        match (a, b) {
            (Some(a), Some(b)) if track.patch() == old.patch() && a == b => (),
            (Some(a), Some(b))
                if track.patch() == old.patch()
                    && a.cables() == b.cables()
                    && a.blocks().len() == b.blocks().len()
                    && a.blocks()
                        .iter()
                        .zip(b.blocks())
                        .all(|(a, b)| a.id() == b.id() && a.kind() == b.kind()) =>
            {
                for (block, (a, b)) in a.blocks().iter().zip(b.blocks()).enumerate() {
                    if a != b {
                        let values = if b.kind().spec().scope == "track" {
                            let [a, b, c] = Effect::settings(b, rate);
                            [a, b, c, 0.0, 0.0, 0.0]
                        } else {
                            BlockDsp::at_rate(b, rate).settings()
                        };
                        send(Change::Block(index, block, values));
                    }
                }
            }
            _ => send(Change::Patch(index, Box::new(graph::build(b, rate)))),
        }
    }
    changes
}

fn note_on(note: Sounding<'_>, frame: usize, frame_at: impl Fn(f64) -> f64) -> NoteOn {
    let end_beat = end_beat(note);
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
