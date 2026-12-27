//! Sound synthesis and offline rendering for Fast Forward.
#![forbid(unsafe_code)]

mod audio;
mod automation;
pub mod blocks;
mod clap_effect;
mod clash;
mod compare;
mod compressor;
mod effects;
pub mod eq;
mod eq_tap;
mod fundamental;
mod graph;
mod hum;
mod inserts;
mod instrument;
mod key;
mod master;
mod measure;
mod meter;
mod mixer;
mod pitch;
mod ramp;
mod render;
mod returns;
mod shift;
pub(crate) mod spectrum;
pub mod speech_onset;
mod strip;
mod tempo;
mod voice;

use audio::AudioLane;
pub use audio::{AudioPool, ClipTransform, Pcm, fade_gain};
use automation::AutomationFrame;
pub use clap_effect::PrepareEffect;
pub use clash::{BandClash, ClashRange, ClashReading, Louder};
pub use compare::{ChangedWindow, Comparison, compare_windows};
pub use compressor::{Compressor, CompressorSettings};
use effects::Stereo;
use eq_tap::EqTapRecorder;
pub use eq_tap::{EqSpectrumTap, LIVE_SPECTRUM_WINDOW, LiveSpectrum, live_spectrum};
use ff_clap::BlockTime;
use ff_core::{CommandError, Cursor, Lane, Pitch, Project, Return, Track, TrackKind};
pub use fundamental::{Fundamental, estimate_fundamental};
use graph::POLYPHONY;
pub use graph::{CompiledPatch, compile};
pub use hum::{HumAnalysis, HumNoteEdge, HumNoteStream, HumSignal, HumSpan};
use inserts::InsertChain;
pub use instrument::hosted::unavailable as clap_unavailable;
use instrument::{Instrument, hosted::Hosted};
pub use key::{Chroma, KeyEstimate, MIN_KEY_CONFIDENCE, chroma, estimate_key};
pub use master::Master;
pub use measure::{Measurement, SmallSpeakerMeasurement, measure};
use meter::Peak;
pub use meter::{
    METER_FLOOR_DBFS, METER_SLOTS, METER_STAGE_SLOTS, MeterBank, MeterFrame, MeterKey,
    MeterReading, StageLevel, StageReading, StripLevel,
};
use mixer::AuditionSlot;
use mixer::LiveSchedule;
pub use mixer::{Audition, LiveChange, PreparedHosted, Retired, live_changes, open_lane_fades};
pub use pitch::{PitchDetector, PitchEstimate};
pub use ramp::Ramp;
pub use render::{BarLevels, Render, render};
use returns::{EffectChain, ReturnMixer};
pub use shift::{MAX_SHIFT_CENTS, shift_pitch};
pub use spectrum::{BandLevel, SpectrumReading};
use std::sync::Arc;
use strip::{
    Sends, apply_volume, automated_gain, linear_value, mixer_lane, pan_gains, volume_lane,
};
pub use tempo::{TempoEstimate, estimate_tempo};
use voice::NoteOn;

/// The sample rate of the mixer and its offline output.
pub const SAMPLE_RATE: u32 = 48_000;

#[derive(Debug)]
struct LiveTelemetry {
    master_peak: Peak,
    master_chain_input: Peak,
    eq_tap: Box<EqTapRecorder>,
}

impl LiveTelemetry {
    fn new() -> Self {
        Self {
            master_peak: Peak::default(),
            master_chain_input: Peak::default(),
            eq_tap: Box::new(EqTapRecorder::new()),
        }
    }
}

/// A deterministic synth mixer starting at frame zero.
#[derive(Debug)]
pub struct Mixer {
    tracks: Vec<Option<Box<TrackMixer>>>,
    sources: Vec<Stereo>,
    returns: Vec<Option<ReturnMixer>>,
    audition: AuditionSlot,
    master: Option<Master>,
    master_effects: EffectChain,
    telemetry: Option<LiveTelemetry>,
    rate: u32,
    tempo: f64,
    frames_per_beat: f64,
    return_only: bool,
    fade_frames: usize,
    frame: usize,
    last_end: Option<f64>,
    auto_end: usize,
    hold_until: Option<usize>,
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Mix,
    Track(&'a Track, Option<Pitch>),
    Return(&'a Arc<Return>),
}

#[derive(Clone, Copy)]
enum Schedule {
    Live,
    Offline { pad: Option<Pitch> },
}

impl Mixer {
    /// Compiles the note schedule and allocates the voices before processing.
    pub fn new(project: &Project) -> Self {
        Self::at_rate(
            project,
            SAMPLE_RATE,
            None,
            Scope::Mix,
            &AudioPool::default(),
            false,
        )
    }

    fn at_rate(
        project: &Project,
        rate: u32,
        end: Option<f64>,
        scope: Scope<'_>,
        pool: &AudioPool,
        live: bool,
    ) -> Self {
        // Only the full mix reaches the master chain.
        let (returns, pad) = match scope {
            Scope::Mix => (project.returns(), None),
            Scope::Track(_, pad) => (&[][..], pad),
            Scope::Return(ret) => (std::slice::from_ref(ret), None),
        };
        let schedule = if live {
            Schedule::Live
        } else {
            Schedule::Offline { pad }
        };
        let frames_per_beat = f64::from(rate) * (60.0 / project.tempo());
        let mut tracks: Vec<_> = project
            .tracks()
            .iter()
            .map(|track| {
                let sends = Sends::new(track, returns, track);
                let routed = match scope {
                    Scope::Mix => live || project.audible(track),
                    Scope::Track(target, _) => track.id() == target.id(),
                    Scope::Return(_) => sends.feeds(0) && project.audible(track),
                };
                if !routed && !matches!(scope, Scope::Mix) {
                    return None;
                }
                let lane = (!live && routed).then(|| volume_lane(track)).flatten();
                let gain = if live || !routed {
                    [0.0; 2]
                } else if lane.is_some() {
                    pan_gains(track.pan())
                } else {
                    strip::strip_gains(track)
                };
                let mut mixer =
                    TrackMixer::compile(project, track, rate, end, gain, pool, schedule);
                mixer.routed = routed;
                if routed {
                    mixer.route_strip(project, track, rate);
                }
                mixer.volume_lane = lane.cloned();
                mixer.sends = sends;
                Some(Box::new(mixer))
            })
            .collect();
        let last_end = tracks
            .iter()
            .flatten()
            .filter_map(|track| track.last_end)
            .reduce(f64::max);
        let auto_end = tracks
            .iter()
            .flatten()
            .map(|track| track.auto_end)
            .max()
            .unwrap_or(0);
        if !matches!(scope, Scope::Mix)
            || tracks.iter().flatten().any(|track| track.hosted.is_some())
        {
            // A detector-only source must not extend the scoped render or feed a strip.
            let detectors = detector_sources(&tracks);
            for ((slot, track), needed) in tracks.iter_mut().zip(project.tracks()).zip(detectors) {
                if needed && slot.is_none() {
                    let mut mixer = TrackMixer::compile(
                        project,
                        track,
                        rate,
                        end,
                        [0.0; 2],
                        pool,
                        Schedule::Offline { pad: None },
                    );
                    mixer.routed = false;
                    *slot = Some(Box::new(mixer));
                } else if !needed && let Some(slot) = slot.as_mut().filter(|slot| !slot.routed) {
                    slot.hosted = None;
                }
            }
            if !matches!(scope, Scope::Mix) {
                compact_scope(&mut tracks);
            }
        }
        Self {
            sources: vec![[0.0; 2]; tracks.len()],
            tracks,
            returns: returns
                .iter()
                .map(|ret| Some(ReturnMixer::new(ret, rate)))
                .collect(),
            audition: AuditionSlot::default(),
            master: matches!(scope, Scope::Mix).then(|| Master::new(project.master(), rate)),
            master_effects: EffectChain::master(project, matches!(scope, Scope::Mix), rate),
            telemetry: None,
            rate,
            tempo: project.tempo(),
            frames_per_beat,
            return_only: matches!(scope, Scope::Return(_)),
            fade_frames: frames(0.01, rate).max(1),
            frame: 0,
            last_end,
            auto_end,
            // A render has a finite tail; live holds end at pedal-up or transport release.
            hold_until: end.or(last_end).filter(|_| !live).map(|s| frames(s, rate)),
        }
    }

    /// Fills interleaved stereo samples without allocating. An unpaired sample is zeroed.
    pub fn process(&mut self, out: &mut [f32]) {
        let (stereo, remainder) = out.as_chunks_mut::<2>();
        for frame in stereo {
            *frame = self.next_frame();
        }
        remainder.fill(0.0);
    }

    fn next_frame(&mut self) -> Stereo {
        self.next_live_frame(self.frame, true)
    }

    /// Mixes one frame at the playhead. While stopped, audio clips are silent.
    pub fn next_live_frame(&mut self, project_frame: usize, playing: bool) -> Stereo {
        self.next_live_frame_at(
            project_frame,
            self.frame_time(project_frame, playing),
            self.offline_hold_due(project_frame),
        )
    }

    /// Mixes one frame with the live clock's exact position for CLAP effects.
    /// `hold_due` checks pedal edges against the same clock as scheduled note-offs.
    #[expect(
        clippy::missing_panics_doc,
        reason = "live insert processing is infallible"
    )]
    pub fn next_live_frame_at(
        &mut self,
        project_frame: usize,
        time: BlockTime,
        hold_due: impl Fn(f64) -> bool,
    ) -> Stereo {
        self.mix_frame(project_frame, time, false, hold_due)
            .expect("live mixer inserts pass through on failure")
    }

    fn frame_time(&self, project_frame: usize, playing: bool) -> BlockTime {
        BlockTime {
            frame: self.frame,
            beat: project_frame as f64 / self.frames_per_beat,
            tempo: self.tempo,
            playing,
        }
    }

    fn offline_hold_due(&self, frame: usize) -> impl Fn(f64) -> bool + use<> {
        let seconds_per_beat = 60.0 / self.tempo;
        let rate = self.rate;
        move |beat| frames(beat * seconds_per_beat, rate) <= frame
    }

    fn mix_frame(
        &mut self,
        project_frame: usize,
        transport: BlockTime,
        flush_master: bool,
        hold_due: impl Fn(f64) -> bool,
    ) -> Result<Stereo, CommandError> {
        let metered = self.telemetry.is_some();
        let time = AutomationFrame {
            project_frame,
            frames_per_beat: self.frames_per_beat,
        };
        let hold_due: Option<&dyn Fn(f64) -> bool> = (transport.playing
            && self.hold_until.is_none_or(|end| self.frame < end))
        .then_some(&hold_due);
        // Gather every detector input at the same frame, before any insert or strip.
        for (source, track) in self.sources.iter_mut().zip(&mut self.tracks) {
            *source = track.as_mut().map_or([0.0; 2], |track| {
                track.sample_source(self.frame, transport.playing, time, hold_due)
            });
        }
        let mut dry = [0.0; 2];
        for (track, &source) in self.tracks.iter_mut().zip(&self.sources) {
            let Some(track) = track.as_mut().filter(|track| track.routed) else {
                continue;
            };
            if metered {
                track.chain_input.add(source);
            }
            let eq_tap = self
                .telemetry
                .as_mut()
                .map(|telemetry| telemetry.eq_tap.as_mut())
                .filter(|tap| tap.matches_track(track.peak.key()));
            let out =
                track
                    .inserts
                    .process(source, &self.sources, transport, time, metered, eq_tap)?;
            let out = track.apply_strip(out, self.frame, time);
            if metered {
                track.peak.add(out);
            }
            for (ret, gain) in self.returns.iter_mut().zip(track.sends.step(time)) {
                if gain != 0.0
                    && let Some(ret) = ret
                {
                    ret.add_input(out, gain);
                }
            }
            dry[0] += out[0];
            dry[1] += out[1];
        }
        let mut frame = if self.return_only { [0.0; 2] } else { dry };
        for ret in self.returns.iter_mut().flatten() {
            let out = ret.process(transport, time, metered)?;
            if metered {
                ret.peak.add(out);
            }
            frame[0] += out[0];
            frame[1] += out[1];
        }
        self.audition.mix(self.frame, &mut frame);
        self.frame += 1;
        if let Some(telemetry) = &mut self.telemetry {
            telemetry.master_chain_input.add(frame);
        }
        let frame = self
            .master_effects
            .process(frame, transport, time, metered)?;
        let out = self.master.as_mut().map_or(frame, |master| {
            master.process_at(if flush_master { [0.0; 2] } else { frame }, Some(time))
        });
        if let Some(telemetry) = &mut self.telemetry {
            telemetry.master_peak.add(out);
        }
        Ok(out)
    }

    /// Publishes the live buffer peaks, per-stage peaks, and compressor/limiter reductions.
    /// Each bank must have only one publishing mixer at a time.
    pub fn publish_meters(&mut self, bank: &MeterBank, frames: usize) {
        let Some(telemetry) = &mut self.telemetry else {
            return;
        };
        let decay = 10.0_f32.powf(-(frames as f32) / self.rate as f32);
        let reduction = self.master.as_ref().map_or(0.0, Master::reduction_db);
        let master = telemetry.master_peak.finish(decay);
        let master_chain = telemetry.master_chain_input.finish(decay);
        let mut writer = bank.begin_publish(master, master_chain, reduction, decay);
        for track in self.tracks.iter_mut().flatten() {
            let owner = track.peak.key();
            writer.strip(&mut track.peak, &mut track.chain_input);
            for (id, peak, gr) in track.inserts.stage_meters() {
                writer.stage(owner, id, peak, gr);
            }
        }
        for ret in self.returns.iter_mut().flatten() {
            let owner = ret.peak.key();
            writer.strip(&mut ret.peak, &mut ret.chain_input);
            for (id, peak, gr) in ret.effects.stage_meters() {
                writer.stage(owner, id, peak, gr);
            }
        }
        for (id, peak, gr) in self.master_effects.stage_meters() {
            writer.stage(meter::MASTER_KEY, id, peak, gr);
        }
        writer.finish();
    }

    /// Syncs the watched-EQ target from `tap` before rendering a live buffer.
    pub fn sync_eq_tap(&mut self, tap: &EqSpectrumTap) {
        if let Some(telemetry) = &mut self.telemetry {
            telemetry.eq_tap.sync(tap);
        }
    }

    /// Publishes any newly captured watched-EQ post-EQ samples to `tap` without allocating.
    pub fn publish_eq_tap(&mut self, tap: &EqSpectrumTap, frames: usize) {
        if let Some(telemetry) = &mut self.telemetry {
            telemetry.eq_tap.publish(tap, frames, self.rate);
        }
    }
}

#[derive(Debug)]
struct TrackMixer {
    events: Vec<Event>,
    next: usize,
    instrument: Instrument,
    hosted: Option<Box<Hosted>>,
    // An active offline lane supplies the volume term, leaving just pan here.
    gain: Stereo,
    volume_lane: Option<Lane>,
    pan_lane: Option<Arc<Lane>>,
    base_gain: f32,
    sends: Sends,
    peak: Peak,
    chain_input: Peak,
    last_end: Option<f64>,
    auto_end: usize,
    live: Option<LiveSchedule>,
    audio: Option<Box<AudioLane>>,
    inserts: InsertChain,
    routed: bool,
}

#[derive(Debug)]
struct Event {
    graph: usize,
    slot: usize,
    note: NoteOn,
}

impl TrackMixer {
    /// Prepares the inserts, pan lane and base gain of a track that reaches the mix.
    fn route_strip(&mut self, project: &Project, track: &Track, rate: u32) {
        self.inserts = InsertChain::compile(project, track, rate);
        self.pan_lane = mixer_lane(ff_core::ControlOwner::Track(track), "pan")
            .cloned()
            .map(Arc::new);
        self.base_gain = strip::base_gain(track);
    }

    fn compile(
        project: &Project,
        track: &Track,
        rate: u32,
        end: Option<f64>,
        gain: Stereo,
        pool: &AudioPool,
        schedule: Schedule,
    ) -> Self {
        let seconds_per_beat = 60.0 / project.tempo();
        if track.kind() == TrackKind::Audio {
            Self::audio(track, project.tempo(), rate, end, gain, pool)
        } else {
            let instrument = Instrument::compile(project, track, rate, pool);
            Self::notes(
                track,
                instrument,
                seconds_per_beat,
                rate,
                end,
                gain,
                schedule,
            )
        }
    }

    fn notes(
        track: &Track,
        instrument: Instrument,
        seconds_per_beat: f64,
        rate: u32,
        end: Option<f64>,
        gain: Stereo,
        schedule: Schedule,
    ) -> Self {
        let (cutoff, pad, mut hosted) = match schedule {
            Schedule::Live => (Some(0.0), None, None),
            Schedule::Offline { pad } => (
                end,
                pad,
                track.clap_id().map(|id| Box::new(Hosted::new(track, id))),
            ),
        };
        // Simulate the allocated gates to find the last surviving release.
        let mut slots = vec![[(0, 0); POLYPHONY]; instrument.graph_count()];
        let mut last_end: Option<f64> = None;
        let cutoff_frame = cutoff.map(|seconds| frames(seconds, rate));
        let has_hold = instrument.has_hold();
        let mut cursor = Cursor::default();
        let events = std::iter::from_fn(|| {
            let note = track.sounding(cursor)?;
            cursor = track.after(cursor);
            Some((note, frames(note.start.beats() * seconds_per_beat, rate)))
        })
        .take_while(|&(_, start)| cutoff_frame.is_none_or(|end| start < end))
        .filter(|(note, _)| pad.is_none_or(|pitch| note.note.pitch() == pitch))
        .enumerate()
        .filter_map(|(order, (note, start))| {
            let beat = if hosted.is_some() {
                note.end.beats()
            } else {
                voice::end_beat(note, has_hold)
            };
            let end = beat * seconds_per_beat;
            let end = cutoff.map_or(end, |cutoff| end.min(cutoff));
            last_end = Some(last_end.map_or(end, |previous| previous.max(end)));
            let end = frames(end, rate).max(start);
            if let Some(hosted) = &mut hosted {
                hosted.gate(order, note.note, start, end);
                return None;
            }
            let (graph, note) = instrument.route(NoteOn::new(note, start, end))?;
            let slots = &mut slots[graph];
            let slot = voice::slot(
                slots
                    .iter()
                    .map(|&(free, order)| (free > start).then_some(order)),
            );
            slots[slot] = (end.saturating_add(instrument.release(graph)), order);
            Some(Event { graph, slot, note })
        })
        .collect();
        if let Some(hosted) = &mut hosted {
            hosted.sort();
        }
        if cutoff.is_none()
            && let Some(end) =
                last_end.and_then(|end| instrument.hold_end(end, seconds_per_beat, rate))
        {
            last_end = Some(end);
        }
        let auto_end = slots
            .iter()
            .flatten()
            .map(|&(free, _)| free)
            .max()
            .unwrap_or(0)
            .max(last_end.map_or(0, |end| frames(end, rate)));
        Self {
            events,
            next: 0,
            instrument,
            hosted,
            last_end,
            auto_end,
            live: None,
            gain,
            volume_lane: None,
            pan_lane: None,
            base_gain: 0.0,
            sends: Sends::default(),
            peak: Peak::new(track.id(), 't'),
            chain_input: Peak::default(),
            audio: None,
            inserts: InsertChain::default(),
            routed: true,
        }
    }

    fn audio(
        track: &Track,
        tempo: f64,
        rate: u32,
        cutoff: Option<f64>,
        gain: Stereo,
        pool: &AudioPool,
    ) -> Self {
        let last_end = track
            .clips()
            .iter()
            .rfind(|clip| !clip.muted())
            .map(|clip| {
                let end = clip.end().beats() * (60.0 / tempo);
                cutoff.map_or(end, |cutoff| end.min(cutoff))
            });
        Self {
            events: Vec::new(),
            next: 0,
            instrument: Instrument::silent(rate, pool),
            hosted: None,
            gain,
            volume_lane: None,
            pan_lane: None,
            base_gain: 0.0,
            sends: Sends::default(),
            peak: Peak::new(track.id(), 't'),
            chain_input: Peak::default(),
            last_end,
            auto_end: last_end.map_or(0, |end| frames(end, rate)),
            live: None,
            audio: Some(Box::new(AudioLane::new(track, tempo, rate, cutoff, pool))),
            inserts: InsertChain::default(),
            routed: true,
        }
    }

    fn sample_source(
        &mut self,
        frame: usize,
        playing: bool,
        time: AutomationFrame,
        hold_due: Option<&dyn Fn(f64) -> bool>,
    ) -> Stereo {
        if let Some(hosted) = &self.hosted {
            return hosted.sample(frame);
        }
        while let Some(event) = self
            .events
            .get(self.next)
            .filter(|event| event.note.start == frame)
        {
            self.instrument.start(event.graph, event.slot, event.note);
            self.next += 1;
        }
        let mut out = match &mut self.audio {
            Some(audio) if playing => audio.sample(time.project_frame),
            Some(_) => [0.0; 2],
            None => self.instrument.sample(frame, Some(time), hold_due),
        };
        if let Some(live) = &mut self.live {
            live.mix_fading(frame, time, hold_due, &mut out);
        }
        out
    }

    fn apply_strip(&mut self, out: Stereo, frame: usize, time: AutomationFrame) -> Stereo {
        let pan = self
            .pan_lane
            .as_deref()
            .map(|lane| pan_gains(linear_value(lane, time)));
        if let Some(live) = &mut self.live {
            live.apply_strip(out, frame, time, pan)
        } else if let Some(pan) = pan {
            let volume = self.volume_lane.as_ref().map_or_else(
                || f64::from(self.base_gain),
                |lane| automated_gain(lane, time.project_frame, time.frames_per_beat),
            );
            apply_volume(out, pan, volume)
        } else if let Some(lane) = &self.volume_lane {
            apply_volume(
                out,
                self.gain,
                automated_gain(lane, time.project_frame, time.frames_per_beat),
            )
        } else {
            [out[0] * self.gain[0], out[1] * self.gain[1]]
        }
    }

    fn pending(&self, frame: usize) -> bool {
        // The pan gains of an audible automated strip are never both zero.
        self.gain.iter().any(|&gain| gain != 0.0)
            && (!self.instrument.voices_free(frame)
                || self.instrument.pending()
                || self.hosted.as_deref().is_some_and(Hosted::pending)
                || self.inserts.pending())
    }
}

fn detector_sources(tracks: &[Option<Box<TrackMixer>>]) -> Vec<bool> {
    let mut needed = vec![false; tracks.len()];
    for index in tracks
        .iter()
        .flatten()
        .flat_map(|track| track.inserts.detectors())
    {
        needed[index] = true;
    }
    needed
}

// Keep just routed tracks and their detector sources in the per-frame passes.
fn compact_scope(tracks: &mut Vec<Option<Box<TrackMixer>>>) {
    let mut next = 0;
    let slots: Vec<_> = tracks
        .iter()
        .map(|track| {
            track.as_ref().map(|_| {
                let slot = next;
                next += 1;
                slot
            })
        })
        .collect();
    for track in tracks.iter_mut().flatten().filter(|track| track.routed) {
        track.inserts.remap_detectors(&slots);
    }
    tracks.retain(Option::is_some);
}

/// Converts seconds to the nearest sample frame, saturating at `usize` bounds.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded sample counts saturate at usize bounds"
)]
pub fn frames(seconds: f64, rate: u32) -> usize {
    (seconds * f64::from(rate)).round() as usize
}
