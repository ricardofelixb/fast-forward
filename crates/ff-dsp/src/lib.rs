//! Sound synthesis and offline rendering for Fast Forward.
#![forbid(unsafe_code)]

pub mod blocks;
mod graph;
mod voice;

use ff_core::{Patch, Project, Track};
use graph::POLYPHONY;
pub use graph::{CompiledPatch, compile};
use voice::NoteOn;

/// The sample rate of the mixer and its offline output.
pub const SAMPLE_RATE: u32 = 48_000;

/// A deterministic synth mixer starting at frame zero.
#[derive(Debug)]
pub struct Mixer {
    tracks: Vec<TrackMixer>,
    frame: usize,
    last_end: Option<f64>,
    auto_end: usize,
}

impl Mixer {
    /// Compiles the note schedule and allocates the voices before processing.
    pub fn new(project: &Project) -> Self {
        let seconds_per_beat = 60.0 / project.tempo();
        let tracks: Vec<_> = project
            .tracks()
            .iter()
            .map(|track| {
                TrackMixer::new(track, project.patch(track.patch()).ok(), seconds_per_beat)
            })
            .collect();
        let last_end = tracks
            .iter()
            .filter_map(|track| track.last_end)
            .reduce(f64::max);
        let auto_end = tracks.iter().map(|track| track.auto_end).max().unwrap_or(0);
        Self {
            tracks,
            frame: 0,
            last_end,
            auto_end,
        }
    }

    /// Returns the full render length in stereo frames, independent of the playhead.
    ///
    /// A fixed tail in seconds overrides the automatic release. Empty projects
    /// always produce 0.1 seconds of silence.
    pub fn frames(&self, tail: Option<f64>) -> usize {
        self.last_end.map_or_else(
            || frames(0.1),
            |end| tail.map_or(self.auto_end, |seconds| frames(end + seconds.max(0.0))),
        )
    }

    /// Fills interleaved stereo samples without allocating. An unpaired sample is zeroed.
    pub fn process(&mut self, out: &mut [f32]) {
        let (stereo, remainder) = out.as_chunks_mut::<2>();
        for frame in stereo {
            let sample = self
                .tracks
                .iter_mut()
                .map(|track| track.sample(self.frame))
                .sum();
            frame.fill(sample);
            self.frame += 1;
        }
        remainder.fill(0.0);
    }
}

#[derive(Debug)]
struct TrackMixer {
    events: Vec<Event>,
    next: usize,
    patch: CompiledPatch,
    gain: f32,
    last_end: Option<f64>,
    auto_end: usize,
}

#[derive(Debug)]
struct Event {
    slot: usize,
    note: NoteOn,
}

impl TrackMixer {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "track gain is applied to f32 samples"
    )]
    fn new(track: &Track, patch: Option<&Patch>, seconds_per_beat: f64) -> Self {
        let patch = patch.map_or_else(|| graph::build(None), compile);
        let mut slots = [(0, 0); POLYPHONY];
        let mut last_end: Option<f64> = None;
        let events = track
            .notes()
            .iter()
            .enumerate()
            .map(|(order, note)| {
                let start = frames(note.start().beats() * seconds_per_beat);
                let end = (note.start().beats() + note.length().beats()) * seconds_per_beat;
                last_end = Some(last_end.map_or(end, |previous| previous.max(end)));
                let end = frames(end);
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
            .max(last_end.map_or(0, frames));
        Self {
            events,
            next: 0,
            patch,
            last_end,
            auto_end,
            gain: if track.muted() {
                0.0
            } else {
                10.0_f32.powf(track.volume_db() as f32 / 20.0)
            },
        }
    }

    fn sample(&mut self, frame: usize) -> f32 {
        while let Some(event) = self
            .events
            .get(self.next)
            .filter(|event| event.note.start == frame)
        {
            self.patch.start(event.slot, event.note);
            self.next += 1;
        }
        self.patch.sample(frame) * self.gain
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded sample counts saturate at usize bounds"
)]
fn frames(seconds: f64) -> usize {
    (seconds * f64::from(SAMPLE_RATE)).round() as usize
}

/// Renders from beat zero at 48 kHz into interleaved stereo samples.
///
/// With no fixed tail, rendering includes the voices' release after the last
/// note. Patches without envelopes fade out after note off.
///
/// ```
/// let project = ff_core::Project::new("empty");
/// let audio = ff_dsp::render(&project, None);
/// assert_eq!(audio.len(), 4_800 * 2);
/// ```
pub fn render(project: &Project, tail: Option<f64>) -> Vec<f32> {
    let mut mixer = Mixer::new(project);
    let mut audio = vec![0.0; mixer.frames(tail).saturating_mul(2)];
    mixer.process(&mut audio);
    audio
}
