//! Sound synthesis and offline rendering for Fast Forward.
#![forbid(unsafe_code)]

mod audio;
mod automation;
pub mod blocks;
mod effects;
mod graph;
mod hum;
mod instrument;
mod master;
mod measure;
mod meter;
mod mixer;
mod pitch;
mod ramp;
mod render;
mod returns;
mod strip;
mod voice;

use audio::AudioLane;
pub use audio::{AudioPool, Pcm};
use effects::Stereo;
use ff_core::{Cursor, Lane, Project, Return, Track, TrackKind};
use graph::POLYPHONY;
pub use graph::{CompiledPatch, compile};
pub use hum::{HumNoteEdge, HumNoteStream, HumSpan};
use instrument::Instrument;
pub use master::Master;
pub use measure::{Measurement, measure};
use meter::Peak;
pub use meter::{
    METER_FLOOR_DBFS, METER_SLOTS, MeterBank, MeterFrame, MeterKey, MeterReading, StripLevel,
};
use mixer::AuditionSlot;
use mixer::LiveSchedule;
pub use mixer::{Audition, LiveChange, Retired, live_changes, open_lane_fades};
pub use pitch::{PitchDetector, PitchEstimate};
pub use render::{Render, render};
use returns::ReturnMixer;
use std::sync::Arc;
use strip::{Sends, apply_volume, automated_gain, volume_lane};
use voice::NoteOn;

/// The sample rate of the mixer and its offline output.
pub const SAMPLE_RATE: u32 = 48_000;

/// A deterministic synth mixer starting at frame zero.
#[derive(Debug)]
pub struct Mixer {
    tracks: Vec<Option<Box<TrackMixer>>>,
    returns: Vec<Option<ReturnMixer>>,
    audition: AuditionSlot,
    master: Option<Master>,
    master_peak: Option<Peak>,
    rate: u32,
    frames_per_beat: f64,
    return_only: bool,
    fade_frames: usize,
    frame: usize,
    last_end: Option<f64>,
    auto_end: usize,
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Mix,
    Track(&'a Track),
    Return(&'a Arc<Return>),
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
        let returns = match scope {
            Scope::Mix => project.returns(),
            Scope::Track(_) => &[],
            Scope::Return(ret) => std::slice::from_ref(ret),
        };
        let frames_per_beat = f64::from(rate) * (60.0 / project.tempo());
        let compile = |track: &Track| {
            let sends = strip::send_gains(track, returns);
            let audible = (matches!(scope, Scope::Track(_)) || project.audible(track))
                && (!matches!(scope, Scope::Return(_)) || sends[0] != 0.0);
            let volume_lane = if !live && audible {
                volume_lane(track).cloned()
            } else {
                None
            };
            let gain = if live || !audible {
                [0.0; 2]
            } else if volume_lane.is_some() {
                strip::pan_gains(track.pan())
            } else {
                strip::strip_gains(track)
            };
            let mut mixer = TrackMixer::compile(project, track, rate, end, gain, pool, live);
            mixer.volume_lane = volume_lane;
            mixer.sends = Sends::new(sends);
            mixer
        };
        let tracks: Vec<_> = match scope {
            Scope::Track(track) => vec![compile(track)],
            _ => project
                .tracks()
                .iter()
                .map(|track| compile(track))
                .collect(),
        };
        let tracks: Vec<_> = tracks
            .into_iter()
            .map(|track| Some(Box::new(track)))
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
        Self {
            tracks,
            returns: returns
                .iter()
                .map(|ret| Some(ReturnMixer::new(ret, rate)))
                .collect(),
            audition: AuditionSlot::default(),
            master: matches!(scope, Scope::Mix).then(|| Master::new(project.master(), rate)),
            master_peak: None,
            rate,
            frames_per_beat,
            return_only: matches!(scope, Scope::Return(_)),
            fade_frames: frames(0.01, rate).max(1),
            frame: 0,
            last_end,
            auto_end,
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
        let metered = self.master_peak.is_some();
        let frames_per_beat = self.frames_per_beat;
        let dry = self
            .tracks
            .iter_mut()
            .flatten()
            .fold([0.0; 2], |[l, r], track| {
                let out = track.sample(self.frame, project_frame, playing, frames_per_beat);
                if metered {
                    track.peak.add(out);
                }
                for (ret, &gain) in self.returns.iter_mut().zip(track.sends.step()) {
                    if gain != 0.0
                        && let Some(ret) = ret
                    {
                        ret.add_input(out, gain);
                    }
                }
                [l + out[0], r + out[1]]
            });
        let mut frame = if self.return_only { [0.0; 2] } else { dry };
        for ret in self.returns.iter_mut().flatten() {
            let out = ret.process();
            if metered {
                ret.peak.add(out);
            }
            frame[0] += out[0];
            frame[1] += out[1];
        }
        self.audition.mix(self.frame, &mut frame);
        self.frame += 1;
        let out = self
            .master
            .as_mut()
            .map_or(frame, |master| master.process(frame));
        if let Some(peak) = &mut self.master_peak {
            peak.add(out);
        }
        out
    }

    /// Publishes the live buffer peaks and current limiter reduction to the bank.
    /// Each bank must have only one publishing mixer at a time.
    pub fn publish_meters(&mut self, bank: &MeterBank, frames: usize) {
        let Some(master_peak) = &mut self.master_peak else {
            return;
        };
        let decay = 10.0_f32.powf(-(frames as f32) / self.rate as f32);
        let reduction = self.master.as_ref().map_or(0.0, Master::reduction_db);
        let peaks = self
            .tracks
            .iter_mut()
            .flatten()
            .map(|track| &mut track.peak)
            .chain(self.returns.iter_mut().flatten().map(|ret| &mut ret.peak));
        bank.publish(peaks, master_peak.finish(decay), reduction, decay);
    }
}

#[derive(Debug)]
struct TrackMixer {
    events: Vec<Event>,
    next: usize,
    instrument: Instrument,
    // An active offline lane supplies the volume term, leaving just pan here.
    gain: Stereo,
    volume_lane: Option<Lane>,
    sends: Sends,
    peak: Peak,
    last_end: Option<f64>,
    auto_end: usize,
    live: Option<LiveSchedule>,
    audio: Option<Box<AudioLane>>,
}

#[derive(Debug)]
struct Event {
    graph: usize,
    slot: usize,
    note: NoteOn,
}

impl TrackMixer {
    fn compile(
        project: &Project,
        track: &Track,
        rate: u32,
        end: Option<f64>,
        gain: Stereo,
        pool: &AudioPool,
        live: bool,
    ) -> Self {
        let seconds_per_beat = 60.0 / project.tempo();
        if track.kind() == TrackKind::Audio {
            Self::audio(track, seconds_per_beat, rate, end, gain, pool)
        } else {
            let instrument = if live {
                // Live graph edits still address one plain patch until kit live routing.
                Instrument::plain(project.patch(track.patch()).ok(), rate, pool)
            } else {
                Instrument::compile(project, track.patch(), rate, pool)
            };
            Self::notes(
                track,
                instrument,
                seconds_per_beat,
                rate,
                if live { Some(0.0) } else { end },
                gain,
            )
        }
    }

    fn notes(
        track: &Track,
        instrument: Instrument,
        seconds_per_beat: f64,
        rate: u32,
        cutoff: Option<f64>,
        gain: Stereo,
    ) -> Self {
        // Simulate the allocated gates to find the last surviving release.
        let mut slots = vec![[(0, 0); POLYPHONY]; instrument.graph_count()];
        let mut last_end: Option<f64> = None;
        let cutoff_frame = cutoff.map(|seconds| frames(seconds, rate));
        let mut cursor = Cursor::default();
        let events = std::iter::from_fn(|| {
            let note = track.sounding(cursor)?;
            cursor = track.after(cursor);
            Some((note, frames(note.start.beats() * seconds_per_beat, rate)))
        })
        .take_while(|&(_, start)| cutoff_frame.is_none_or(|end| start < end))
        .enumerate()
        .filter_map(|(order, (note, start))| {
            let end = voice::end_beat(note) * seconds_per_beat;
            let end = cutoff.map_or(end, |cutoff| end.min(cutoff));
            last_end = Some(last_end.map_or(end, |previous| previous.max(end)));
            let end = frames(end, rate).max(start);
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
            last_end,
            auto_end,
            live: None,
            gain,
            volume_lane: None,
            sends: Sends::default(),
            peak: Peak::new(track.id(), 't'),
            audio: None,
        }
    }

    fn audio(
        track: &Track,
        seconds_per_beat: f64,
        rate: u32,
        cutoff: Option<f64>,
        gain: Stereo,
        pool: &AudioPool,
    ) -> Self {
        let last_end = track.clips().last().map(|clip| {
            let end = clip.end().beats() * seconds_per_beat;
            cutoff.map_or(end, |cutoff| end.min(cutoff))
        });
        Self {
            events: Vec::new(),
            next: 0,
            instrument: Instrument::plain(None, rate, pool),
            gain,
            volume_lane: None,
            sends: Sends::default(),
            peak: Peak::new(track.id(), 't'),
            last_end,
            auto_end: last_end.map_or(0, |end| frames(end, rate)),
            live: None,
            audio: Some(Box::new(AudioLane::new(
                track,
                seconds_per_beat,
                rate,
                cutoff,
                pool,
            ))),
        }
    }

    fn sample(
        &mut self,
        frame: usize,
        project_frame: usize,
        playing: bool,
        frames_per_beat: f64,
    ) -> Stereo {
        while let Some(event) = self
            .events
            .get(self.next)
            .filter(|event| event.note.start == frame)
        {
            self.instrument.start(event.graph, event.slot, event.note);
            self.next += 1;
        }
        if self.live.is_some() {
            return self.sample_live(frame, project_frame, playing, frames_per_beat);
        }
        let out = self.audio.as_mut().map_or_else(
            || self.instrument.sample(frame),
            |audio| {
                if playing {
                    audio.sample(project_frame)
                } else {
                    [0.0; 2]
                }
            },
        );
        if let Some(lane) = &self.volume_lane {
            apply_volume(
                out,
                self.gain,
                automated_gain(lane, project_frame, frames_per_beat),
            )
        } else {
            [out[0] * self.gain[0], out[1] * self.gain[1]]
        }
    }

    fn pending(&self) -> bool {
        // The pan gains of an audible automated strip are never both zero.
        self.gain.iter().any(|&gain| gain != 0.0) && self.instrument.pending()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded sample counts saturate at usize bounds"
)]
fn frames(seconds: f64, rate: u32) -> usize {
    (seconds * f64::from(rate)).round() as usize
}
