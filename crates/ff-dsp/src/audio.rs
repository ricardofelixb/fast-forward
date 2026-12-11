use std::{collections::BTreeMap, sync::Arc};

use ff_core::{AudioClip, Clip, FadeCurve, Track};

use crate::{effects::Stereo, frames};

const FADE: usize = 64;

/// A clip's stereo PCM at one sample rate, with samples in -1..=1.
#[derive(Clone, Debug)]
pub struct Pcm {
    /// Frames per second. Must be positive.
    pub rate: u32,
    /// Left and right samples for each frame.
    pub frames: Box<[[f32; 2]]>,
}

impl Pcm {
    /// Returns the duration in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.rate)
    }
}

/// Shared PCM for the references available at the mixer's sample rate.
#[derive(Clone, Debug, Default)]
pub struct AudioPool {
    plain: BTreeMap<String, Arc<Pcm>>,
    shifted: BTreeMap<(String, i32), Arc<Pcm>>,
}

impl AudioPool {
    /// Makes a decoded file available under its stored reference.
    pub fn insert(&mut self, reference: String, pcm: Arc<Pcm>) {
        self.plain.insert(reference, pcm);
    }

    /// Makes a pitch-shifted copy of a file available to clips using that shift.
    pub fn insert_shifted(&mut self, file: String, cents: i32, pcm: Arc<Pcm>) {
        self.shifted.insert((file, cents), pcm);
    }

    /// Looks up the original PCM without touching the file system.
    pub fn get(&self, reference: &str) -> Option<&Arc<Pcm>> {
        self.plain.get(reference)
    }

    /// Looks up a clip's PCM, including its pitch shift, before playback.
    pub fn clip(&self, audio: &AudioClip) -> Option<&Arc<Pcm>> {
        match audio.pitch_cents() {
            0 => self.get(audio.file()),
            cents => self.shifted.get(&(audio.file().to_owned(), cents)),
        }
    }

    pub(crate) fn changed(&self, before: &Self, track: &Track) -> bool {
        track
            .clips()
            .iter()
            .filter_map(|clip| clip.audio())
            .any(|audio| pcm_changed(before.clip(audio), self.clip(audio)))
    }

    pub(crate) fn reference_changed(&self, before: &Self, file: &str) -> bool {
        pcm_changed(before.get(file), self.get(file))
    }
}

fn pcm_changed(before: Option<&Arc<Pcm>>, after: Option<&Arc<Pcm>>) -> bool {
    match (before, after) {
        (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
        (None, None) => false,
        _ => true,
    }
}

#[derive(Clone, Copy, Debug)]
struct Joint {
    start: usize,
    end: usize,
    curve: FadeCurve,
}

impl Joint {
    fn gain(self, frame: usize, rising: bool) -> f32 {
        let elapsed = if rising {
            frame.saturating_sub(self.start)
        } else {
            self.end.saturating_sub(frame)
        };
        shaped_gain(elapsed, self.end - self.start, self.curve)
    }
}

#[derive(Debug)]
struct Pass {
    start: usize,
    end: usize,
    stop: usize,
    pcm: Arc<Pcm>,
    offset_frame: usize,
    gain: f32,
    fade_in_frames: usize,
    fade_out_frames: usize,
    curve: FadeCurve,
    incoming: Option<Joint>,
    outgoing: Option<Joint>,
}

impl Pass {
    fn begin(&self) -> usize {
        self.incoming.map_or(self.start, |joint| joint.start)
    }

    fn sample(&self, frame: usize, seek_fade: f32) -> Stereo {
        let elapsed = frame.saturating_sub(self.start);
        let Some(sample) = self
            .offset_frame
            .saturating_add(elapsed)
            .checked_sub(self.start.saturating_sub(frame))
            .and_then(|source| self.pcm.frames.get(source))
        else {
            return [0.0; 2];
        };
        let end = self.end.min(self.stop);
        let declick = FADE.min(end.saturating_sub(self.start) / 2);
        let remaining = end.saturating_sub(frame + 1);
        let mut edge = seek_fade;
        let mut authored = 1.0_f32;
        if let Some(joint) = self.incoming {
            authored = joint.gain(frame, true);
        } else if self.fade_in_frames > 0 {
            authored = shaped_gain(elapsed, self.fade_in_frames, self.curve);
        } else {
            edge = edge.min(fade_in(elapsed, declick));
        }
        if let Some(joint) = self.outgoing {
            authored = authored.min(joint.gain(frame, false));
        } else {
            if self.fade_out_frames > 0 {
                authored = authored.min(shaped_gain(
                    self.end - frame - 1,
                    self.fade_out_frames,
                    self.curve,
                ));
            }
            if self.fade_out_frames == 0 || self.stop < self.end {
                edge = edge.min(fade_in(remaining, declick));
            }
        }
        let gain = self.gain * (authored * edge);
        sample.map(|channel| channel * gain)
    }
}

#[derive(Debug)]
pub(crate) struct AudioLane {
    passes: Vec<Pass>,
    current: usize,
    next_frame: Option<usize>,
    fade_start: Option<usize>,
}

impl AudioLane {
    pub(crate) fn new(
        track: &Track,
        seconds_per_beat: f64,
        rate: u32,
        cutoff: Option<f64>,
        pool: &AudioPool,
    ) -> Self {
        let cutoff = cutoff.map_or(usize::MAX, |seconds| frames(seconds, rate));
        let at = |clip: &Clip, pass| frames(pass_beat(clip, pass) * seconds_per_beat, rate);
        let duration = |beats| frames(beats * seconds_per_beat, rate);
        let mut passes = Vec::new();
        let mut incoming = None;
        for (index, clip) in track.clips().iter().enumerate() {
            let outgoing = track.clips().get(index + 1).and_then(|next| {
                let length = duration(track.crossfade_beats(index + 1));
                if length == 0 {
                    return None;
                }
                let center = at(next, 0);
                let length = length
                    .min(center - at(clip, clip.loops() - 1))
                    .min(at(next, 1) - center);
                let curve = next.audio()?.curve();
                (length > 0).then(|| Joint {
                    start: center - length / 2,
                    end: center.saturating_add(length.div_ceil(2)),
                    curve,
                })
            });
            let first_joint = std::mem::replace(&mut incoming, outgoing);
            let Some(audio) = clip.audio() else { continue };
            let Some(pcm) = pool.clip(audio).filter(|pcm| pcm.rate == rate) else {
                continue;
            };
            let offset_frame = frames(audio.offset(), rate);
            let gain = crate::master::volume_gain(audio.gain_db());
            for pass in 0..clip.loops() {
                let first = pass == 0;
                let last = pass + 1 == clip.loops();
                let incoming = first_joint.filter(|_| first);
                let outgoing = outgoing.filter(|_| last);
                let start = at(clip, pass);
                let end = at(clip, pass + 1);
                let stop = outgoing.map_or(end, |joint| joint.end).min(cutoff);
                if incoming.map_or(start, |joint| joint.start) < stop {
                    let length = end - start;
                    let fade_in_frames = if first {
                        duration(audio.fade_in()).min(length)
                    } else {
                        0
                    };
                    let fade_out_frames = if last {
                        duration(audio.fade_out()).min(length)
                    } else {
                        0
                    };
                    passes.push(Pass {
                        start,
                        end,
                        stop,
                        offset_frame,
                        gain,
                        pcm: Arc::clone(pcm),
                        fade_in_frames,
                        fade_out_frames,
                        curve: audio.curve(),
                        incoming,
                        outgoing,
                    });
                }
            }
        }
        Self {
            passes,
            current: 0,
            next_frame: None,
            fade_start: None,
        }
    }

    pub(crate) fn restart(&mut self, frame: usize) {
        self.current = self.passes.partition_point(|pass| pass.stop <= frame);
        self.next_frame = Some(frame);
        self.fade_start = self
            .passes
            .get(self.current)
            .filter(|pass| pass.begin() < frame)
            .map(|_| frame);
    }

    pub(crate) fn sample(&mut self, frame: usize) -> Stereo {
        if self.next_frame == Some(frame) {
            while let Some(pass) = self
                .passes
                .get(self.current)
                .filter(|pass| pass.stop <= frame)
            {
                self.current += 1;
                if self
                    .passes
                    .get(self.current)
                    .is_none_or(|next| next.begin() >= pass.stop)
                {
                    self.fade_start = None;
                }
            }
        } else {
            self.current = self.passes.partition_point(|pass| pass.stop <= frame);
            self.fade_start = None;
        }
        self.next_frame = frame.checked_add(1);
        let seek_fade = self
            .fade_start
            .map_or(1.0, |start| fade_in(frame - start, FADE));
        // Each joint takes at most half of either neighboring pass, so coverage
        // stays sorted by both begin and stop, with at most two simultaneous passes.
        let mut sum = [0.0; 2];
        for pass in &self.passes[self.current..] {
            if pass.begin() > frame {
                break;
            }
            let [left, right] = pass.sample(frame, seek_fade);
            sum[0] += left;
            sum[1] += right;
        }
        sum
    }
}

fn pass_beat(clip: &Clip, pass: u32) -> f64 {
    if pass == clip.loops() {
        clip.end().beats()
    } else {
        clip.length()
            .beats()
            .mul_add(f64::from(pass), clip.start().beats())
    }
}

fn shaped_gain(elapsed: usize, length: usize, curve: FadeCurve) -> f32 {
    if elapsed >= length {
        return 1.0;
    }
    fade_gain(curve, elapsed as f32 / length as f32)
}

/// Evaluate an authored fade curve at normalized progress from silence to full gain.
pub fn fade_gain(curve: FadeCurve, progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    match curve {
        FadeCurve::Linear => t,
        FadeCurve::EqualPower => (std::f32::consts::FRAC_PI_2 * t).sin(),
        FadeCurve::Exponential => (10.0_f32.powf(3.0 * t) - 1.0) / 999.0,
    }
}

fn fade_in(elapsed: usize, length: usize) -> f32 {
    if elapsed < length {
        elapsed as f32 / length as f32
    } else {
        1.0
    }
}
