use ff_dsp::Pcm;
use rubato::{Fft, FixedSync, Resampler, audioadapter_buffers::direct::InterleavedSlice};

/// Converts stereo PCM to a positive session rate with an FFT resampler.
/// Equal rates return a copy. The length is rounded to the nearest frame.
///
/// # Panics
/// Panics if a rate is zero or the resampled clip does not fit in memory.
#[must_use]
pub fn resample(pcm: &Pcm, rate: u32) -> Pcm {
    if rate == pcm.rate {
        return pcm.clone();
    }
    let input_frames = pcm.frames.len();
    let denominator = u128::from(pcm.rate);
    let rounded = (input_frames as u128 * u128::from(rate) + denominator / 2) / denominator;
    let rounded = usize::try_from(rounded).expect("the resampled frame count must fit in memory");
    if rounded == 0 {
        return Pcm {
            rate,
            frames: Box::new([]),
        };
    }
    let mut fft = Fft::<f32>::new(pcm.rate as usize, rate as usize, 1024, 2, FixedSync::Both)
        .expect("both sample rates are positive");
    let input = InterleavedSlice::new(pcm.frames.as_flattened(), 2, input_frames)
        .expect("every input frame has two samples");
    let capacity = fft.process_all_needed_output_len(input_frames);
    let mut output = vec![[0.0; 2]; capacity];
    let mut buffer = InterleavedSlice::new_mut(output.as_flattened_mut(), 2, capacity)
        .expect("every output frame has room for two samples");
    fft.process_all_into_buffer(&input, &mut buffer, input_frames, None)
        .expect("the FFT buffers are sized for the whole clip");
    output.truncate(rounded);
    for sample in output.as_flattened_mut() {
        *sample = sample.clamp(-1.0, 1.0);
    }
    Pcm {
        rate,
        frames: output.into_boxed_slice(),
    }
}
