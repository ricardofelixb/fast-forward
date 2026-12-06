//! Sound synthesis and offline rendering for Fast Forward.
#![forbid(unsafe_code)]

mod audio;
pub mod blocks;
mod effects;
mod graph;
mod master;
mod measure;
mod mixer;
mod ramp;
mod render;
mod returns;
mod strip;
mod voice;

pub use audio::Pcm;
use effects::Stereo;
use ff_core::{Cursor, Patch, Project, Track};
use graph::POLYPHONY;
pub use graph::{CompiledPatch, compile};
pub use master::Master;
pub use measure::{Measurement, measure};
use mixer::AuditionSlot;
use mixer::LiveSchedule;
pub use mixer::{Audition, LiveChange, Retired, live_changes};
pub use render::{Render, render};
use returns::ReturnMixer;
use strip::Sends;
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
    fade_frames: usize,
    frame: usize,
    last_end: Option<f64>,
    auto_end: usize,
}

impl Mixer {
    /// Compiles the note schedule and allocates the voices before processing.
    pub fn new(project: &Project) -> Self {
        Self::at_rate(project, SAMPLE_RATE, None, None)
    }

    fn at_rate(project: &Project, rate: u32, end: Option<f64>, solo: Option<&Track>) -> Self {
        let seconds_per_beat = 60.0 / project.tempo();
        let returns = if solo.is_some() {
            &[][..]
        } else {
            project.returns()
        };
        let compile = |track: &Track| {
            let mut mixer = TrackMixer::new(
                track,
                project.patch(track.patch()).ok(),
                seconds_per_beat,
                rate,
                end,
                strip::strip_gains(project, track, solo.is_some()),
            );
            mixer.sends = Sends::new(strip::send_gains(track, returns));
            mixer
        };
        let tracks: Vec<_> = solo.map_or_else(
            || {
                project
                    .tracks()
                    .iter()
                    .map(|track| compile(track))
                    .collect()
            },
            |track| vec![compile(track)],
        );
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
            master: solo.is_none().then(|| Master::new(project.master(), rate)),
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
        let mut frame = self
            .tracks
            .iter_mut()
            .flatten()
            .fold([0.0; 2], |[l, r], track| {
                let out = track.sample(self.frame);
                for (ret, &gain) in self.returns.iter_mut().zip(track.sends.step()) {
                    if gain != 0.0
                        && let Some(ret) = ret
                    {
                        ret.add_input(out, gain);
                    }
                }
                [l + out[0], r + out[1]]
            });
        for ret in self.returns.iter_mut().flatten() {
            let [left, right] = ret.process();
            frame[0] += left;
            frame[1] += right;
        }
        self.audition.mix(self.frame, &mut frame);
        self.frame += 1;
        self.master
            .as_mut()
            .map_or(frame, |master| master.process(frame))
    }
}

#[derive(Debug)]
struct TrackMixer {
    events: Vec<Event>,
    next: usize,
    patch: Box<CompiledPatch>,
    gain: Stereo,
    sends: Sends,
    last_end: Option<f64>,
    auto_end: usize,
    live: Option<LiveSchedule>,
}

#[derive(Debug)]
struct Event {
    slot: usize,
    note: NoteOn,
}

impl TrackMixer {
    fn new(
        track: &Track,
        patch: Option<&Patch>,
        seconds_per_beat: f64,
        rate: u32,
        cutoff: Option<f64>,
        gain: Stereo,
    ) -> Self {
        let patch = Box::new(graph::build(patch, rate));
        let mut slots = [(0, 0); POLYPHONY];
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
        .map(|(order, (note, start))| {
            let end = voice::end_beat(note) * seconds_per_beat;
            let end = cutoff.map_or(end, |cutoff| end.min(cutoff));
            last_end = Some(last_end.map_or(end, |previous| previous.max(end)));
            let end = frames(end, rate).max(start);
            let slot = slots
                .iter()
                .position(|&(free, _)| free <= start)
                .unwrap_or_else(|| {
                    slots
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, (_, order))| *order)
                        .expect("a track always has voice slots")
                        .0
                });
            slots[slot] = (end.saturating_add(patch.release), order);
            Event {
                slot,
                note: NoteOn::new(note, start, end),
            }
        })
        .collect();
        let auto_end = slots
            .iter()
            .map(|&(free, _)| free)
            .max()
            .unwrap_or(0)
            .max(last_end.map_or(0, |end| frames(end, rate)));
        Self {
            events,
            next: 0,
            patch,
            last_end,
            auto_end,
            live: None,
            gain,
            sends: Sends::default(),
        }
    }

    fn sample(&mut self, frame: usize) -> Stereo {
        while let Some(event) = self
            .events
            .get(self.next)
            .filter(|event| event.note.start == frame)
        {
            self.patch.start(event.slot, event.note);
            self.next += 1;
        }
        if self.live.is_some() {
            return self.sample_live(frame);
        }
        let [left, right] = self.patch.sample(frame);
        [left * self.gain[0], right * self.gain[1]]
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
