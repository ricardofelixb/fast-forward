use std::{f32::consts::TAU, ops::Range, sync::Arc};

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex32};
use rubato::{
    Async, FixedAsync, Resampler, SincInterpolationParameters, WindowFunction,
    audioadapter_buffers::direct::InterleavedSlice,
};

use crate::{Pcm, effects::Stereo, spectrum::hann};

/// Largest supported transposition in either direction, in cents.
pub const MAX_SHIFT_CENTS: i32 = 1200;

/// Transposes stereo PCM offline without changing its rate or frame count.
///
/// Zero cents copies the input bits. Larger shifts are clamped to an octave;
/// callers that reject out-of-range shifts must validate before calling.
/// Shifted samples are clamped to `-1.0..=1.0`.
#[must_use]
pub fn shift_pitch(pcm: &Pcm, cents: i32) -> Pcm {
    transform(pcm, cents, 1.0, None)
}

/// The clip-relative swing map, in output frames before the warp.
pub(crate) struct SwingWarp {
    pub origin: f64,
    pub step: f64,
    pub delay: f64,
}

impl SwingWarp {
    // Invert the warp: find the straight analysis position for a swung output frame.
    fn straight_frame(&self, frame: f64) -> f64 {
        if frame <= self.origin {
            return frame;
        }
        let pair = self.step * 2.0;
        let within = (frame - self.origin) % pair;
        let midpoint = self.step + self.delay;
        let mapped = if within <= midpoint {
            within * (self.step / midpoint)
        } else {
            self.step + (within - midpoint) * (self.step / (self.step - self.delay))
        };
        frame - within + mapped
    }
}

/// Prepares stereo PCM for a clip's independent duration, pitch and swing changes.
///
/// `duration_scale` is the positive ratio of source BPM to project BPM.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the output length is the sample count scaled by a positive tempo ratio"
)]
pub(crate) fn transform(
    pcm: &Pcm,
    cents: i32,
    duration_scale: f64,
    swing: Option<&SwingWarp>,
) -> Pcm {
    if (cents == 0 && duration_scale.to_bits() == 1.0_f64.to_bits() && swing.is_none())
        || pcm.frames.is_empty()
    {
        return pcm.clone();
    }
    let cents = cents.clamp(-MAX_SHIFT_CENTS, MAX_SHIFT_CENTS);
    let pitch_ratio = 2.0_f64.powf(f64::from(cents) / f64::from(MAX_SHIFT_CENTS));
    let pitched;
    let input = if cents == 0 {
        &pcm.frames[..]
    } else {
        pitched = resample(&pcm.frames, pitch_ratio.recip());
        &pitched
    };
    let len = (pcm.frames.len() as f64 * duration_scale).round() as usize;
    // Swing changes the stretch ratio at grid boundaries. Use ~11 ms windows
    // to keep nearby grains from smearing the transients at those boundaries.
    let window = window_size(pcm.rate);
    let window = if swing.is_some() {
        (window / 8).max(8)
    } else {
        window
    };
    Pcm {
        rate: pcm.rate,
        frames: Vocoder::new(window).stretch(input, len, pitch_ratio * duration_scale, swing),
    }
}

fn window_size(rate: u32) -> usize {
    match rate {
        44_100 | 48_000 => 4096,
        96_000 => 8192,
        // The octave-up shift needs at least one analysis frame per hop.
        _ => usize::try_from((u64::from(rate) * 85).div_ceil(1000))
            .expect("85 ms at any u32 sample rate fits in usize")
            .next_power_of_two()
            .max(8),
    }
}

pub(super) fn resample(input: &[Stereo], ratio: f64) -> Vec<Stereo> {
    let params =
        SincInterpolationParameters::new(128, WindowFunction::BlackmanHarris).f_cutoff(0.95);
    let mut sinc = Async::new_sinc(ratio, 1.0, &params, 1024, 2, FixedAsync::Input)
        .expect("the caller supplies a positive ratio and the sinc configuration is valid");
    let frames = input.len();
    let input = InterleavedSlice::new(input.as_flattened(), 2, frames)
        .expect("every input frame has two samples");
    let capacity = sinc.process_all_needed_output_len(frames);
    let mut output = vec![[0.0; 2]; capacity];
    let mut buffer = InterleavedSlice::new_mut(output.as_flattened_mut(), 2, capacity)
        .expect("every output frame has room for two samples");
    // This also removes the sinc's startup delay before the vocoder aligns the windows.
    let (_, written) = sinc
        .process_all_into_buffer(&input, &mut buffer, frames, None)
        .expect("the sinc buffers are sized for the whole clip");
    output.truncate(written);
    output
}

struct Vocoder {
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    time: Vec<f32>,
    bins: [Vec<Complex32>; 2],
    scratch: Vec<Complex32>,
    phases: PhaseLock,
}

impl Vocoder {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Hann weights match the f32 FFT"
    )]
    fn new(size: usize) -> Self {
        let mut fft = RealFftPlanner::new();
        let forward = fft.plan_fft_forward(size);
        let inverse = fft.plan_fft_inverse(size);
        Self {
            window: (0..size).map(|i| hann(i, size) as f32).collect(),
            time: forward.make_input_vec(),
            bins: std::array::from_fn(|_| forward.make_output_vec()),
            scratch: vec![
                Complex32::default();
                forward.get_scratch_len().max(inverse.get_scratch_len())
            ],
            phases: PhaseLock::new(size / 2 + 1),
            forward,
            inverse,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded analysis centres are nonnegative and bounded by the resampled clip plus one hop"
    )]
    fn stretch(
        &mut self,
        input: &[Stereo],
        len: usize,
        ratio: f64,
        swing: Option<&SwingWarp>,
    ) -> Box<[Stereo]> {
        let size = self.window.len();
        // Keep analysis windows overlapping even during strong compression.
        let min_ratio = swing.map_or(ratio, |warp| ratio * (1.0 - warp.delay / warp.step));
        let hop = ((size / 4) as f64 * (2.0 * min_ratio).min(1.0)).floor() as usize;
        let hop = hop.max(1);
        let mut output = vec![[0.0; 2]; len].into_boxed_slice();
        let mut weights = vec![0.0; len];
        let mut previous = 0;
        for step in 0..=len.div_ceil(hop) {
            let synthesis = step * hop;
            let frame = synthesis as f64;
            let straight = swing.map_or(frame, |warp| warp.straight_frame(frame));
            let analysis = (straight / ratio).round() as usize;
            self.analyse(input, analysis);
            self.phases
                .apply(&mut self.bins, size, analysis - previous, hop);
            self.overlap_add(&mut output, &mut weights, synthesis);
            previous = analysis;
        }
        for (frame, weight) in output.iter_mut().zip(weights) {
            // realfft's inverse is unscaled.
            let scale = (weight * size as f32).recip();
            for sample in frame {
                *sample = (*sample * scale).clamp(-1.0, 1.0);
            }
        }
        output
    }

    fn analyse(&mut self, input: &[Stereo], centre: usize) {
        let (frames, window) = window_span(centre, self.window.len(), input.len());
        for (channel, bins) in self.bins.iter_mut().enumerate() {
            self.time.fill(0.0);
            for ((time, weight), frame) in self.time[window.clone()]
                .iter_mut()
                .zip(&self.window[window.clone()])
                .zip(&input[frames.clone()])
            {
                *time = frame[channel] * weight;
            }
            self.forward
                .process_with_scratch(&mut self.time, bins, &mut self.scratch)
                .expect("all buffers match the forward FFT plan");
        }
    }

    fn overlap_add(&mut self, output: &mut [Stereo], weights: &mut [f32], centre: usize) {
        let (frames, window) = window_span(centre, self.window.len(), output.len());
        let hann = &self.window[window.clone()];
        for (channel, bins) in self.bins.iter_mut().enumerate() {
            // DC and Nyquist must remain real in a one-sided spectrum.
            bins[0].im = 0.0;
            bins[self.window.len() / 2].im = 0.0;
            self.inverse
                .process_with_scratch(bins, &mut self.time, &mut self.scratch)
                .expect("all buffers match the inverse FFT plan");
            for ((frame, sample), weight) in output[frames.clone()]
                .iter_mut()
                .zip(&self.time[window.clone()])
                .zip(hann)
            {
                frame[channel] += sample * weight;
            }
        }
        for (sum, weight) in weights[frames].iter_mut().zip(hann) {
            *sum += weight * weight;
        }
    }
}

// A centred window reads zero outside the clip, without allocating the padding.
fn window_span(centre: usize, size: usize, len: usize) -> (Range<usize>, Range<usize>) {
    let half = size / 2;
    let frame = centre.saturating_sub(half).min(len);
    let window = half.saturating_sub(centre);
    let count = (size - window).min(len - frame);
    (frame..frame + count, window..window + count)
}

struct PhaseLock {
    previous: Vec<Complex32>,
    reference: Vec<Complex32>,
    power: Vec<f32>,
    rotations: Vec<Complex32>,
    peaks: Vec<usize>,
}

impl PhaseLock {
    fn new(bins: usize) -> Self {
        Self {
            previous: vec![Complex32::default(); bins],
            reference: vec![Complex32::default(); bins],
            power: vec![0.0; bins],
            rotations: vec![Complex32::new(1.0, 0.0); bins],
            peaks: Vec::with_capacity(bins),
        }
    }

    fn apply(
        &mut self,
        [left, right]: &mut [Vec<Complex32>; 2],
        size: usize,
        analysis: usize,
        synthesis: usize,
    ) {
        let mut total_rise = 0.0;
        let mut squared_rises = 0.0;
        let mut previous_magnitude = 0.0;
        for (bin, (&left, &right)) in left.iter().zip(right.iter()).enumerate() {
            let mid = left + right;
            let stronger = if left.norm_sqr() >= right.norm_sqr() {
                left
            } else {
                right
            };
            // Near cancellation the mid phase is ill-conditioned. Keep the side's energy.
            let reference = if mid.norm_sqr() <= f32::EPSILON * stronger.norm_sqr() {
                stronger
            } else {
                mid
            };
            self.reference[bin] = reference;
            self.power[bin] = reference.norm_sqr();
            let previous = self.previous[bin].norm_sqr().sqrt();
            previous_magnitude += previous;
            let change = self.power[bin].sqrt() - previous;
            total_rise += change;
            squared_rises += change.max(0.0).powi(2);
        }
        // For an equal rise in k bins, the squared net rise divided by the
        // sum of squared rises is k. Require a rise spread over a fraction
        // of the spectrum, rather than a gain change on a set of harmonics.
        let spread_floor = self.power.len() as f32 / 16.0;
        if total_rise > 0.125 * previous_magnitude
            && total_rise.powi(2) > spread_floor * squared_rises
        {
            self.rotations.fill(Complex32::new(1.0, 0.0));
        } else if analysis != 0 {
            self.advance(size, analysis, synthesis);
            for ((left, right), &rotation) in
                left.iter_mut().zip(right.iter_mut()).zip(&self.rotations)
            {
                *left *= rotation;
                *right *= rotation;
            }
        }
        std::mem::swap(&mut self.previous, &mut self.reference);
    }

    fn advance(&mut self, size: usize, analysis: usize, synthesis: usize) {
        self.peaks.clear();
        for (bin, power) in self.power.windows(5).enumerate() {
            if power[2] > power[0].max(power[1]).max(power[3]).max(power[4]) {
                self.peaks.push(bin + 2);
            }
        }
        let advance = |bin: usize, rotation: Complex32| {
            let previous = self.previous[bin];
            if previous.norm_sqr() == 0.0 {
                return rotation;
            }
            let observed = self.reference[bin] * previous.conj();
            let turns = |hop| TAU * (bin.wrapping_mul(hop) % size) as f32 / size as f32;
            let expected = turns(analysis);
            let residual = observed.arg() - expected;
            let residual = residual - TAU * (residual / TAU).round();
            // Subtract the observed input phase advance from the desired output advance.
            let delta =
                turns(synthesis) - expected + residual * (synthesis as f32 / analysis as f32 - 1.0);
            Complex32::from_polar(1.0, rotation.arg() + delta)
        };
        if self.peaks.is_empty() {
            for (bin, rotation) in self.rotations.iter_mut().enumerate() {
                *rotation = advance(bin, *rotation);
            }
            return;
        }
        // Read last frame's rotations at all new peaks before writing their regions.
        for &peak in &self.peaks {
            self.rotations[peak] = advance(peak, self.rotations[peak]);
        }
        let mut start = 0;
        for (index, &peak) in self.peaks.iter().enumerate() {
            let end = self
                .peaks
                .get(index + 1)
                .map_or(self.rotations.len(), |&next| {
                    usize::midpoint(peak, next) + 1
                });
            let rotation = self.rotations[peak];
            self.rotations[start..end].fill(rotation);
            start = end;
        }
    }
}
