use std::{collections::BTreeMap, sync::Arc};

use ff_core::Track;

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
pub struct AudioPool(BTreeMap<String, Arc<Pcm>>);

impl AudioPool {
    /// Makes a decoded file available under its stored reference.
    pub fn insert(&mut self, reference: String, pcm: Arc<Pcm>) {
        self.0.insert(reference, pcm);
    }

    /// Looks up a stored reference without touching the file system.
    pub fn get(&self, reference: &str) -> Option<&Arc<Pcm>> {
        self.0.get(reference)
    }

    pub(crate) fn changed(&self, before: &Self, track: &Track) -> bool {
        track
            .clips()
            .iter()
            .filter_map(|clip| clip.audio())
            .any(|audio| self.reference_changed(before, audio.file()))
    }

    pub(crate) fn reference_changed(&self, before: &Self, file: &str) -> bool {
        match (before.get(file), self.get(file)) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        }
    }
}

#[derive(Debug)]
struct Pass {
    start: usize,
    end: usize,
    pcm: Arc<Pcm>,
    offset_frame: usize,
    gain: f32,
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
        let mut passes = Vec::new();
        for clip in track.clips() {
            let Some(audio) = clip.audio() else { continue };
            let Some(pcm) = pool.get(audio.file()).filter(|pcm| pcm.rate == rate) else {
                continue;
            };
            let at = |pass| {
                let beat = if pass == clip.loops() {
                    clip.end().beats()
                } else {
                    clip.length()
                        .beats()
                        .mul_add(f64::from(pass), clip.start().beats())
                };
                frames(beat * seconds_per_beat, rate)
            };
            let offset_frame = frames(audio.offset(), rate);
            let gain = crate::master::volume_gain(audio.gain_db());
            for pass in 0..clip.loops() {
                let start = at(pass);
                let end = at(pass + 1).min(cutoff);
                if start < end {
                    passes.push(Pass {
                        start,
                        end,
                        offset_frame,
                        gain,
                        pcm: Arc::clone(pcm),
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
        self.current = self.passes.partition_point(|pass| pass.end <= frame);
        self.next_frame = Some(frame);
        self.fade_start = self
            .passes
            .get(self.current)
            .filter(|pass| pass.start < frame)
            .map(|_| frame);
    }

    pub(crate) fn sample(&mut self, frame: usize) -> Stereo {
        if self.next_frame != Some(frame) {
            self.current = self.passes.partition_point(|pass| pass.end <= frame);
            self.fade_start = None;
        } else if self
            .passes
            .get(self.current)
            .is_some_and(|pass| pass.end <= frame)
        {
            self.current += 1;
            self.fade_start = None;
        }
        self.next_frame = frame.checked_add(1);
        let Some(pass) = self
            .passes
            .get(self.current)
            .filter(|pass| pass.start <= frame)
        else {
            return [0.0; 2];
        };
        let elapsed = frame - pass.start;
        let Some(sample) = pass
            .pcm
            .frames
            .get(pass.offset_frame.saturating_add(elapsed))
        else {
            return [0.0; 2];
        };
        let fade = FADE.min((pass.end - pass.start) / 2);
        let edge = elapsed.min(pass.end - frame - 1);
        let seek_fade = self
            .fade_start
            .map_or(1.0, |start| fade_in(frame - start, FADE));
        let gain = pass.gain * fade_in(edge, fade).min(seek_fade);
        sample.map(|channel| channel * gain)
    }
}

fn fade_in(elapsed: usize, length: usize) -> f32 {
    if elapsed < length {
        elapsed as f32 / length as f32
    } else {
        1.0
    }
}
