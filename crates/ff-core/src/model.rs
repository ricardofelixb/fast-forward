use std::{
    num::NonZeroU16,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::{Deserialize, Serialize};

use crate::{Patch, Pitch, Scale, Ticks};

mod automation;
mod clap_state;
mod clip;
mod document;
mod file;
pub(crate) mod inserts;
mod kits;
mod patches;
mod returns;
mod sounds;
mod timing;
mod walk;
pub use automation::{
    AutomationParam, AutomationScale, AutomationTarget, EqControl, Lane, Point, split_eq_target,
    split_param_target,
};
pub(crate) use clip::valid_audio_path;
pub use clip::{AudioClip, AudioSwing, Clip, FadeCurve, SwingGrid};
pub use document::{
    CommandError, Document, EditPhase, GestureId, Outcome, PreparedTune, TuneSetting,
};
pub use file::FileError;
pub use inserts::{
    CompressorSettings, DetectorSource, EQ_BAND_COUNT, EqBand, EqBandKind, EqShape, Insert,
    InsertEffect, InsertKind,
};
pub(crate) use kits::factory_kits;
pub use kits::{Kit, Pad};
pub use returns::{Return, ReturnEffect, Send};
pub use walk::{Cursor, Sounding};

/// A song and its tracks in creation order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    name: String,
    tempo: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<Scale>,
    #[serde(rename = "loop")]
    loop_region: LoopRegion,
    master: Master,
    tracks: Vec<Arc<Track>>,
    returns: Vec<Arc<Return>>,
    #[serde(default)]
    patches: Vec<Arc<Patch>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kits: Vec<Arc<Kit>>,
    next_id: NextId,
}

impl Project {
    /// Visits CLAP instruments, inserts and bus effects in mixer order.
    /// Each entry has a mixer strip ID, a target ID and its sound.
    pub fn clap_targets(&self) -> impl Iterator<Item = (&str, &str, &ClapSound)> {
        let tracks = self.tracks.iter().flat_map(|track| {
            track
                .clap_sound()
                .map(|sound| (track.id(), track.id(), sound))
                .into_iter()
                .chain(track.inserts.iter().filter_map(|insert| {
                    let InsertEffect::Clap(sound) = insert.effect() else {
                        return None;
                    };
                    Some((track.id(), insert.id(), sound))
                }))
        });
        tracks.chain(
            self.returns
                .iter()
                .map(|ret| (ret.id(), ret.effects()))
                .chain([("master", self.master.effects())])
                .flat_map(|(owner, effects)| {
                    effects.iter().filter_map(move |effect| {
                        effect.clap().map(|sound| (owner, effect.id(), sound))
                    })
                }),
        )
    }

    /// Finds a CLAP sound by track ID (instrument) or effect ID (insert or bus).
    pub fn clap_target(&self, id: &str) -> Option<&ClapSound> {
        self.tracks
            .iter()
            .find_map(|track| track.clap_target(id))
            .or_else(|| {
                self.returns
                    .iter()
                    .find_map(|ret| ret.effects.clap_target(id))
            })
            .or_else(|| self.master.effects.clap_target(id))
    }

    /// Resolves a command-facing CLAP target ID to its live key.
    pub fn clap_key(&self, id: &str) -> ClapTargetKey {
        self.tracks
            .iter()
            .find(|track| track.id() == id)
            .map_or_else(
                || ClapTargetKey::Effect(id.to_owned()),
                |track| ClapTargetKey::Instrument(track.key()),
            )
    }

    /// Resolves a live CLAP key to the target ID in this snapshot.
    pub fn clap_id_for_key<'a>(&'a self, key: &'a ClapTargetKey) -> Option<&'a str> {
        match key {
            ClapTargetKey::Instrument(key) => self.track_by_key(*key).map(Track::id),
            ClapTargetKey::Effect(id) => Some(id),
        }
    }

    /// Finds a CLAP sound by its live key.
    pub fn clap_sound_for_key(&self, key: &ClapTargetKey) -> Option<&ClapSound> {
        match key {
            ClapTargetKey::Instrument(key) => self.track_by_key(*key)?.clap_sound(),
            ClapTargetKey::Effect(id) => self.clap_target(id),
        }
    }

    /// Records captured instrument bytes without changing the assignment or revision.
    pub fn capture_clap_state(&mut self, source: &Track, bytes: &Arc<[u8]>) {
        if let Some(sound) = source.clap_sound() {
            self.capture_clap_target(&ClapTargetKey::Instrument(source.key()), sound, bytes);
        }
    }

    /// Records captured plugin bytes only in a matching assignment and revision.
    pub fn capture_clap_target(
        &mut self,
        key: &ClapTargetKey,
        source: &ClapSound,
        bytes: &Arc<[u8]>,
    ) {
        let matches =
            |sound: &ClapSound| sound.same_revision(source) && sound.state() != Some(bytes);
        let sound = match key {
            ClapTargetKey::Instrument(key) => self
                .tracks
                .iter_mut()
                .find(|track| track.key() == *key && track.clap_sound().is_some_and(matches))
                .and_then(|track| Arc::make_mut(track).clap_sound_mut()),
            ClapTargetKey::Effect(id) => self.clap_target_mut(id, matches),
        };
        if let Some(sound) = sound {
            sound.state = Some(Arc::clone(bytes));
        }
    }

    /// Starts a state revision for a prepared edit, retaining the assignment.
    /// Returns false if no CLAP target has this ID.
    pub fn revise_clap_target(&mut self, id: &str, bytes: Arc<[u8]>) -> bool {
        let Some(sound) = self.clap_target_mut(id, |_| true) else {
            return false;
        };
        sound.revise(bytes);
        true
    }

    fn clap_target_mut(
        &mut self,
        id: &str,
        matches: impl Fn(&ClapSound) -> bool,
    ) -> Option<&mut ClapSound> {
        if let Some(track) = self
            .tracks
            .iter_mut()
            .find(|track| track.clap_target(id).is_some_and(&matches))
        {
            return Arc::make_mut(track).clap_target_mut(id);
        }
        if let Some(ret) = self
            .returns
            .iter_mut()
            .find(|ret| ret.effects.clap_target(id).is_some_and(&matches))
        {
            return Arc::make_mut(ret).effects.clap_target_mut(id);
        }
        if self.master.effects.clap_target(id).is_some_and(matches) {
            return self.master.effects.clap_target_mut(id);
        }
        None
    }

    /// Starts a song with no tracks at 120 BPM.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            tempo: 120.0,
            scale: None,
            loop_region: LoopRegion {
                enabled: false,
                start: Ticks::ZERO,
                end: Ticks::SIXTEEN_BEATS,
            },
            master: Master {
                volume_db: 0.0,
                limiter: true,
                limiter_gain_db: 0.0,
                effects: returns::EffectChain::default(),
            },
            tracks: Vec::new(),
            returns: Vec::new(),
            patches: Vec::new(),
            kits: Vec::new(),
            next_id: NextId {
                track: 1,
                note: 1,
                clip: 1,
                ret: 1,
                insert: 1,
            },
        }
    }

    /// Returns the song name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the tempo in beats per minute.
    pub fn tempo(&self) -> f64 {
        self.tempo
    }

    /// Returns the song scale, if one is set.
    pub fn scale(&self) -> Option<&Scale> {
        self.scale.as_ref()
    }

    /// Returns the loop settings.
    pub fn loop_region(&self) -> &LoopRegion {
        &self.loop_region
    }

    /// Returns the master output settings.
    pub fn master(&self) -> &Master {
        &self.master
    }

    /// Returns tracks in creation order.
    pub fn tracks(&self) -> &[Arc<Track>] {
        &self.tracks
    }

    /// Finds the same logical track in this snapshot, independent of its position or ID.
    pub fn track_by_key(&self, key: TrackKey) -> Option<&Track> {
        self.tracks
            .iter()
            .find(|track| track.key() == key)
            .map(Arc::as_ref)
    }

    /// Simulates a positional ID swap without exposing a command or changing the file format.
    #[cfg(feature = "test-layout")]
    #[doc(hidden)]
    pub fn swap_test_tracks(&mut self, a: usize, b: usize) {
        let a_id = self.tracks[a].id.clone();
        let b_id = self.tracks[b].id.clone();
        self.tracks.swap(a, b);
        Arc::make_mut(&mut self.tracks[a]).id = a_id;
        Arc::make_mut(&mut self.tracks[b]).id = b_id;
    }

    /// Returns the effect returns in creation order.
    pub fn returns(&self) -> &[Arc<Return>] {
        &self.returns
    }

    /// Returns whether any track is soloed.
    pub fn any_soloed(&self) -> bool {
        self.tracks.iter().any(|track| track.soloed())
    }

    /// Returns whether the track is heard in the mix. Solo overrides mute.
    pub fn audible(&self, track: &Track) -> bool {
        track.soloed() || (!track.muted() && !self.any_soloed())
    }

    /// Copies the mix with one track and its sends muted, all solos cleared, and a flat master.
    /// Existing mutes on other tracks and returns are preserved.
    ///
    /// # Errors
    /// Returns `unknown_track` if the excluded track does not exist.
    pub fn mix_without_track(&self, id: &str) -> Result<Self, CommandError> {
        let excluded = self.track_index(id)?;
        let mut mix = self.clone();
        for (index, track) in mix.tracks.iter_mut().enumerate() {
            if index == excluded || track.soloed() {
                let track = Arc::make_mut(track);
                track.soloed = false;
                track.muted |= index == excluded;
            }
        }
        mix.master.volume_db = 0.0;
        mix.master.limiter = false;
        mix.master.effects = returns::EffectChain::default();
        Ok(mix)
    }

    /// Numeric suffix that the next successful note addition will receive.
    pub fn next_note_number(&self) -> u64 {
        self.next_id.note
    }
}

/// The gain, effects and limiter settings for the full mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Master {
    /// Master gain in decibels.
    pub volume_db: f64,
    /// Whether the master limiter is enabled.
    pub limiter: bool,
    /// Input boost in decibels, applied only while limiting is enabled.
    #[serde(default)]
    pub limiter_gain_db: f64,
    #[serde(default, skip_serializing_if = "returns::EffectChain::is_empty")]
    effects: returns::EffectChain,
}

impl Master {
    /// Returns the effects in signal processing order, before the limiter.
    pub fn effects(&self) -> &[ReturnEffect] {
        self.effects.effects()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct NextId {
    track: u64,
    note: u64,
    clip: u64,
    #[serde(rename = "return")]
    ret: u64,
    #[serde(default = "first_id", skip_serializing_if = "is_first_id")]
    insert: u64,
}

const fn first_id() -> u64 {
    1
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes field checks by reference"
)]
const fn is_first_id(id: &u64) -> bool {
    *id == first_id()
}

/// The playback loop, disabled by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopRegion {
    #[serde(rename = "on", alias = "enabled")]
    enabled: bool,
    start: Ticks,
    end: Ticks,
}

impl LoopRegion {
    /// Returns whether looping is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the start of the loop.
    pub fn start(&self) -> Ticks {
        self.start
    }

    /// Returns the end of the loop.
    pub fn end(&self) -> Ticks {
        self.end
    }
}

/// The kind of clips a track can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// A track that plays stored notes through a patch or kit.
    Notes,
    /// A track that plays audio files.
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum TrackSound {
    Native(String),
    Clap(ClapSound),
}

/// A saved CLAP instrument or effect, with its document-local identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClapSound {
    clap_id: String,
    #[serde(skip)]
    assignment: Arc<()>,
    #[serde(skip)]
    revision: Arc<()>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "clap_state")]
    state: Option<Arc<[u8]>>,
}

impl ClapSound {
    fn new(clap_id: String) -> Self {
        Self {
            clap_id,
            assignment: Arc::new(()),
            revision: Arc::new(()),
            state: None,
        }
    }

    /// The saved plugin descriptor ID, independent of what's installed.
    pub fn clap_id(&self) -> &str {
        &self.clap_id
    }

    /// The plugin's saved state. No state means factory defaults.
    pub fn state(&self) -> Option<&Arc<[u8]>> {
        self.state.as_ref()
    }

    /// Whether these sounds refer to the same assignment across document edits.
    pub fn same_assignment(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.assignment, &other.assignment)
    }

    /// Whether these sounds share the same revision of the same assignment.
    pub fn same_revision(&self, other: &Self) -> bool {
        self.same_assignment(other) && Arc::ptr_eq(&self.revision, &other.revision)
    }

    /// A live host can retain this marker and compare it by pointer identity.
    pub fn revision(&self) -> &Arc<()> {
        &self.revision
    }

    fn revise(&mut self, bytes: Arc<[u8]>) {
        self.state = Some(bytes);
        self.revision = Arc::new(());
    }

    fn validate_id(&self, owner: &str) -> Result<(), FileError> {
        if self.clap_id.trim().is_empty() {
            return Err(FileError::Patch(format!("{owner} has an empty CLAP ID")));
        }
        Ok(())
    }
}

impl Default for TrackSound {
    fn default() -> Self {
        Self::Native(patches::default_patch())
    }
}

/// Process-local identity of a track, shared by edits and undo snapshots.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TrackKey(u64);

/// Live identity of a CLAP target. Effect IDs are already independent of track position.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ClapTargetKey {
    /// Instrument on a logical track.
    Instrument(TrackKey),
    /// Track insert, return effect, or master effect.
    Effect(String),
}

#[derive(Clone, Debug)]
struct TrackIdentity(TrackKey);

impl Default for TrackIdentity {
    fn default() -> Self {
        static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
        let key = NEXT_KEY
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |key| {
                key.checked_add(1)
            })
            .expect("track identities cannot be exhausted in one process");
        Self(TrackKey(key))
    }
}

impl PartialEq for TrackIdentity {
    fn eq(&self, _other: &Self) -> bool {
        // Track equality compares saved content, not which runtime instance holds it.
        true
    }
}

/// A named sequence of clips with mixer controls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    #[serde(skip)]
    identity: TrackIdentity,
    id: String,
    name: String,
    kind: TrackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input_channel: Option<NonZeroU16>,
    volume_db: f64,
    muted: bool,
    pan: f64,
    soloed: bool,
    sends: Vec<Send>,
    automation: Vec<Lane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inserts: Vec<Insert>,
    #[serde(default)]
    patch: TrackSound,
    clips: Vec<Clip>,
}

impl Track {
    /// Returns the track ID used by commands and saved projects.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the logical track identity for live state and history.
    pub const fn key(&self) -> TrackKey {
        self.identity.0
    }

    /// Returns the track name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the kind of clips this track holds.
    pub fn kind(&self) -> TrackKind {
        self.kind
    }

    /// Returns the assigned 1-based input channel, independent of the current device.
    pub fn input_channel(&self) -> Option<NonZeroU16> {
        self.input_channel
    }

    /// Returns this track's post-fader sends in project return order.
    pub fn sends(&self) -> &[Send] {
        &self.sends
    }

    /// Returns the track's automation lanes.
    pub fn automation(&self) -> &[Lane] {
        &self.automation
    }

    /// Returns the track gain in decibels.
    pub fn volume_db(&self) -> f64 {
        self.volume_db
    }

    /// Returns whether the track is muted.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Returns the stereo position from hard left (-1) to hard right (1).
    pub fn pan(&self) -> f64 {
        self.pan
    }

    /// Returns whether this track is soloed.
    pub fn soloed(&self) -> bool {
        self.soloed
    }

    /// Returns the catalog reference if the track uses a native patch or kit.
    pub fn patch(&self) -> Option<&str> {
        match &self.patch {
            TrackSound::Native(reference) => Some(reference),
            TrackSound::Clap(_) => None,
        }
    }

    /// The track's CLAP instrument, if any.
    pub fn clap_sound(&self) -> Option<&ClapSound> {
        match &self.patch {
            TrackSound::Native(_) => None,
            TrackSound::Clap(sound) => Some(sound),
        }
    }

    fn clap_sound_mut(&mut self) -> Option<&mut ClapSound> {
        match &mut self.patch {
            TrackSound::Native(_) => None,
            TrackSound::Clap(sound) => Some(sound),
        }
    }

    fn clap_target(&self, id: &str) -> Option<&ClapSound> {
        if id == self.id() {
            return self.clap_sound();
        }
        let insert = self.inserts.iter().find(|insert| insert.id() == id)?;
        match insert.effect() {
            InsertEffect::Clap(sound) => Some(sound),
            _ => None,
        }
    }

    fn clap_target_mut(&mut self, id: &str) -> Option<&mut ClapSound> {
        if id == self.id() {
            self.clap_sound_mut()
        } else {
            self.clap_insert_mut(id)
        }
    }

    /// Returns the saved instrument descriptor ID, independent of what's installed.
    pub fn clap_id(&self) -> Option<&str> {
        self.clap_sound().map(ClapSound::clap_id)
    }

    /// Whether these tracks refer to the same CLAP assignment across document edits.
    pub fn same_clap_assignment(&self, other: &Self) -> bool {
        self.clap_sound()
            .zip(other.clap_sound())
            .is_some_and(|(a, b)| a.same_assignment(b))
    }

    /// Whether these tracks share the same revision of the same CLAP assignment.
    pub fn same_clap_revision(&self, other: &Self) -> bool {
        self.clap_sound()
            .zip(other.clap_sound())
            .is_some_and(|(a, b)| a.same_revision(b))
    }

    /// A live host can retain this marker and compare it by pointer identity.
    pub fn clap_revision(&self) -> Option<&Arc<()>> {
        self.clap_sound().map(ClapSound::revision)
    }

    /// Returns the instrument's saved state. No state means factory defaults.
    pub fn clap_state(&self) -> Option<&Arc<[u8]>> {
        self.clap_sound().and_then(ClapSound::state)
    }

    /// Returns clips ordered by start.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Returns the number of stored notes across all clips.
    pub fn note_count(&self) -> usize {
        self.clips.iter().map(|clip| clip.notes().len()).sum()
    }

    /// Collects the track's stored notes in song order.
    pub fn notes(&self) -> Vec<&Note> {
        let mut notes: Vec<_> = self.stored_notes().collect();
        // A trimmed clip can store notes past the start of its neighbor.
        notes.sort_unstable_by(|a, b| a.order(b));
        notes
    }

    fn stored_notes(&self) -> impl Iterator<Item = &Note> {
        self.clips.iter().flat_map(Clip::notes)
    }
}

/// A pitched event on a track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    id: String,
    pitch: Pitch,
    start: Ticks,
    length: Ticks,
    vel: u8,
}

impl Note {
    fn starts_in(&self, from: Option<Ticks>, to: Option<Ticks>) -> bool {
        from.is_none_or(|start| self.start >= start) && to.is_none_or(|end| self.start < end)
    }

    fn order(&self, other: &Self) -> std::cmp::Ordering {
        (self.start, self.pitch, &self.id).cmp(&(other.start, other.pitch, &other.id))
    }

    /// Returns the stable note identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the MIDI pitch.
    pub fn pitch(&self) -> Pitch {
        self.pitch
    }

    /// Returns the time when the note starts.
    pub fn start(&self) -> Ticks {
        self.start
    }

    /// Returns the time the note is held before release.
    pub fn length(&self) -> Ticks {
        self.length
    }

    /// Returns the stored end before any clip boundary cuts the note.
    pub fn end(&self) -> Ticks {
        self.start.plus(self.length)
    }

    /// Returns the MIDI velocity.
    pub fn vel(&self) -> u8 {
        self.vel
    }
}
