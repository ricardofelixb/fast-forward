use std::{collections::BTreeMap, sync::Arc};

use ff_core::{AudioClip, Clip, FadeCurve, SwingGrid, Track};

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

/// A non-native clip playback variant, keyed by pitch, duration scale and swing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClipTransform {
    cents: i32,
    duration_scale: u64,
    swing: Option<SwingTransform>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SwingTransform {
    grid: SwingGrid,
    amount: u64,
    seconds_per_beat: u64,
    offset: u64,
}

impl ClipTransform {
    /// Returns the required transform, or `None` when the original PCM can be used.
    pub fn for_clip(audio: &AudioClip, tempo: f64) -> Option<Self> {
        let cents = audio.pitch_cents();
        let duration_scale = audio.duration_scale(tempo);
        let swing = audio.swing().map(|swing| SwingTransform {
            grid: swing.grid,
            amount: swing.amount.to_bits(),
            seconds_per_beat: (60.0 / tempo).to_bits(),
            offset: (audio.loop_offset() * duration_scale).to_bits(),
        });
        let duration_scale = duration_scale.to_bits();
        (cents != 0 || duration_scale != 1.0_f64.to_bits() || swing.is_some()).then_some(Self {
            cents,
            duration_scale,
            swing,
        })
    }

    /// Prepares a variant away from the processing thread.
    pub fn prepare(self, pcm: &Pcm) -> Pcm {
        let swing = self.swing.and_then(|swing| {
            let delay = swing.grid.delay(f64::from_bits(swing.amount)).beats();
            let frames_per_beat = f64::from_bits(swing.seconds_per_beat) * f64::from(pcm.rate);
            (delay > 0.0).then(|| crate::shift::SwingWarp {
                origin: frames(f64::from_bits(swing.offset), pcm.rate) as f64,
                step: swing.grid.step().beats() * frames_per_beat,
                delay: delay * frames_per_beat,
            })
        });
        crate::shift::transform(
            pcm,
            self.cents,
            f64::from_bits(self.duration_scale),
            swing.as_ref(),
        )
    }
}

/// Shared PCM for the references available at the mixer's sample rate.
#[derive(Clone, Debug, Default)]
pub struct AudioPool {
    plain: BTreeMap<String, Arc<Pcm>>,
    prepared: BTreeMap<String, BTreeMap<ClipTransform, Arc<Pcm>>>,
}

impl AudioPool {
    /// Makes a decoded file available under its stored reference.
    pub fn insert(&mut self, reference: String, pcm: Arc<Pcm>) {
        self.plain.insert(reference, pcm);
    }

    /// Makes a transformed copy of a file available to clips using that variant.
    pub fn insert_prepared(&mut self, file: String, transform: ClipTransform, pcm: Arc<Pcm>) {
        self.prepared
            .entry(file)
            .or_default()
            .insert(transform, pcm);
    }

    /// Looks up the original PCM without touching the file system.
    pub fn get(&self, reference: &str) -> Option<&Arc<Pcm>> {
        self.plain.get(reference)
    }

    /// Looks up a clip's PCM, including tempo and pitch changes, before playback.
    pub fn clip(&self, audio: &AudioClip, tempo: f64) -> Option<&Arc<Pcm>> {
        match ClipTransform::for_clip(audio, tempo) {
            None => self.get(audio.file()),
            Some(transform) => self.prepared.get(audio.file())?.get(&transform),
        }
    }

    pub(crate) fn changed(&self, before: &Self, track: &Track, tempo: f64) -> bool {
        track
            .clips()
            .iter()
            .filter_map(|clip| clip.audio())
            .any(|audio| pcm_changed(before.clip(audio, tempo), self.clip(audio, tempo)))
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

// Use the original pass's timeline rounding when this head is a source continuation.
// A later offset or tempo edit can instead give it a distinct source start.
fn pass_offset_frame(clip: &Clip, audio: &AudioClip, first: bool, tempo: f64, rate: u32) -> usize {
    let scale = audio.duration_scale(tempo);
    let origin = audio.loop_offset();
    if !first {
        return frames(origin * scale, rate);
    }
    let phase = audio.head_phase();
    let expected = origin + phase.beats() * audio.source_seconds_per_beat(tempo);
    if phase != ff_core::Ticks::ZERO
        && (expected - audio.offset()).abs() <= f64::EPSILON * expected.abs() * 4.0
        && let Ok(start) = clip.start().checked_sub(phase)
        && start >= ff_core::Ticks::ZERO
    {
        let seconds_per_beat = 60.0 / tempo;
        let elapsed = frames(clip.start().beats() * seconds_per_beat, rate)
            - frames(start.beats() * seconds_per_beat, rate);
        frames(origin * scale, rate).saturating_add(elapsed)
    } else {
        frames(audio.offset() * scale, rate)
    }
}

// Keep one declick envelope across a cut within a continuous source pass.
fn push_pass(passes: &mut Vec<Pass>, pass: Pass, continuation: bool) {
    if continuation
        && let Some(previous) = passes.last_mut()
        && previous.end == pass.start
        && previous.stop == pass.start
        && previous.outgoing.is_none()
        && pass.incoming.is_none()
        && previous.fade_out_frames == 0
        && pass.fade_in_frames == 0
        && previous.gain.to_bits() == pass.gain.to_bits()
        && previous.curve == pass.curve
        && Arc::ptr_eq(&previous.pcm, &pass.pcm)
        && previous
            .offset_frame
            .saturating_add(pass.start - previous.start)
            == pass.offset_frame
    {
        previous.end = pass.end;
        previous.stop = pass.stop;
        previous.fade_out_frames = pass.fade_out_frames;
        previous.outgoing = pass.outgoing;
    } else {
        passes.push(pass);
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
        tempo: f64,
        rate: u32,
        cutoff: Option<f64>,
        pool: &AudioPool,
    ) -> Self {
        let seconds_per_beat = 60.0 / tempo;
        let cutoff = cutoff.map_or(usize::MAX, |seconds| frames(seconds, rate));
        let at =
            |clip: &Clip, pass| frames(clip.pass_boundary(pass).beats() * seconds_per_beat, rate);
        let duration = |beats| frames(beats * seconds_per_beat, rate);
        let mut passes = Vec::new();
        let mut incoming = None;
        for (index, clip) in track.clips().iter().enumerate() {
            if clip.muted() {
                incoming = None;
                continue;
            }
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
            let Some(pcm) = pool.clip(audio, tempo).filter(|pcm| pcm.rate == rate) else {
                continue;
            };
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
                    push_pass(
                        &mut passes,
                        Pass {
                            start,
                            end,
                            stop,
                            offset_frame: pass_offset_frame(clip, audio, first, tempo, rate),
                            gain,
                            pcm: Arc::clone(pcm),
                            fade_in_frames,
                            fade_out_frames,
                            curve: audio.curve(),
                            incoming,
                            outgoing,
                        },
                        first && audio.head_phase() != ff_core::Ticks::ZERO,
                    );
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
