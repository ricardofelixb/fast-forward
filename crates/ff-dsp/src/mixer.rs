use std::{mem, sync::Arc};

use ff_core::{Note, Project, Track};

use crate::{
    CompiledPatch, Mixer, TrackMixer,
    blocks::BlockDsp,
    effects::{Effect, Stereo},
    graph,
    ramp::Ramp,
    voice::NoteOn,
};

#[derive(Debug)]
pub(crate) struct LiveSchedule {
    notes: Arc<Track>,
    next: usize,
    gain: Ramp<1>,
    fading: Option<Fading>,
}

#[derive(Debug)]
struct Fading {
    patch: Box<CompiledPatch>,
    start: usize,
    end: usize,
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
    Gain(usize, f32),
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
                fade.patch.release_keyboard(pitch, frame);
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

    /// Gives sounding previews their project IDs without restarting their voices.
    pub fn adopt_previews(&mut self, track: &str, id: impl Fn(u64) -> Option<u64>) {
        if let Some(track) = self.live_track(|candidate| candidate == track) {
            track.patch.adopt(&id);
            if let Some(fade) = track.live.as_mut().and_then(|live| live.fading.as_mut()) {
                fade.patch.adopt(id);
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
                    .is_some_and(|live| matches(live.notes.id()))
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
        let index = match &change.0 {
            Change::Gain(index, _)
            | Change::Block(index, ..)
            | Change::Notes(index, _)
            | Change::Patch(index, _) => *index,
            Change::Layout(_) => unreachable!("track layout applied above"),
        };
        let Some(track) = self.tracks.get_mut(index).and_then(Option::as_mut) else {
            return Some(Retired { _data: change.0 });
        };
        let Some(live) = &mut track.live else {
            return Some(Retired { _data: change.0 });
        };
        match change.0 {
            Change::Gain(_, gain) => live.gain.set([f64::from(gain)], self.fade_frames),
            Change::Block(_, block, values) => {
                track.patch.configure(block, values, self.fade_frames);
            }
            Change::Notes(_, notes) => {
                let old = mem::replace(&mut live.notes, notes);
                live.position(self.frame, &frame_at);
                track.patch.notes(live.notes.notes(), self.frame, |beat| {
                    frame_index(frame_at(beat))
                });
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
                    patch: mem::replace(&mut track.patch, patch),
                    start: self.frame,
                    end: self.frame + self.fade_frames,
                });
            }
            Change::Layout(_) => unreachable!("track layout applied above"),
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
                    _data: Change::Patch(index, fade.patch),
                });
            }
        }
        None
    }
}

impl LiveSchedule {
    fn position(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        self.next = self
            .notes
            .notes()
            .partition_point(|note| frame_at(note.start().beats()) < frame as f64);
    }
}

impl TrackMixer {
    fn init_live(&mut self, track: &Arc<Track>) {
        self.live = Some(LiveSchedule {
            notes: Arc::clone(track),
            next: 0,
            gain: Ramp::new([f64::from(self.gain)]),
            fading: None,
        });
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "track gain is applied to f32 samples"
    )]
    pub(crate) fn sample_live(&mut self, frame: usize) -> Stereo {
        let live = self.live.as_mut().expect("live track has a schedule");
        if let Some([gain]) = live.gain.step() {
            self.gain = gain as f32;
        }
        let [mut l, mut r] = self.patch.sample(frame);
        if let Some(fade) = &mut live.fading
            && frame < fade.end
        {
            let gain = (fade.end - frame) as f32 / (fade.end - fade.start) as f32;
            let [a, b] = fade.patch.sample(frame);
            l += a * gain;
            r += b * gain;
        }
        [l * self.gain, r * self.gain]
    }

    fn schedule(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        let Some(live) = &mut self.live else { return };
        while let Some(note) = live.notes.notes().get(live.next) {
            if frame_at(note.start().beats()) > frame as f64 {
                break;
            }
            live.next += 1;
            // A tempo edit can round a previously due onset to an earlier frame.
            self.patch.trigger(note_on(note, frame, &frame_at), frame);
        }
    }
}

/// Compiles only changes between two snapshots, keeping unaffected tracks and voices in place.
pub fn live_changes(before: &Project, after: &Project, rate: u32) -> Vec<LiveChange> {
    let mut changes = Vec::new();
    let mut send = |message| changes.push(LiveChange(message));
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
                    false,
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
    for (index, (track, old)) in after.tracks().iter().zip(previous).enumerate() {
        let Some(old) = old.map(|i| &before.tracks()[i]) else {
            continue;
        };
        if track.muted() != old.muted() || track.volume_db().to_bits() != old.volume_db().to_bits()
        {
            send(Change::Gain(index, TrackMixer::gain(track, false)));
        }
        if !Arc::ptr_eq(track, old) && track.notes() != old.notes() {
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

fn note_on(note: &Note, frame: usize, frame_at: impl Fn(f64) -> f64) -> NoteOn {
    let end_beat = note.start().beats() + note.length().beats();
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
