use std::{io::BufWriter, path::Path};

use anyhow::{Result, ensure};
use ff_core::Project;
use ff_dsp::{Mixer, SAMPLE_RATE};
use hound::{SampleFormat, WavSpec, WavWriter};
use tempfile::NamedTempFile;

pub(crate) fn render(project: &Project, path: &Path, tail: Option<f64>) -> Result<(f64, f32)> {
    const CHANNELS: usize = 2;
    // RIFF stores its byte count in 32 bits. Reserve space for its headers.
    const MAX_FRAMES: usize = (u32::MAX as usize - 256) / (CHANNELS * size_of::<f32>());
    let mut mixer = Mixer::new(project);
    let frames = mixer.frames(tail);
    ensure!(
        frames <= MAX_FRAMES,
        "the render is too long for a WAV file."
    );
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let mut file = NamedTempFile::new_in(parent.unwrap_or_else(|| Path::new(".")))?;
    let spec = WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut wav = WavWriter::new(BufWriter::new(file.as_file_mut()), spec)?;
    let mut buffer = [0.0; 1024 * CHANNELS];
    let mut peak = 0.0_f32;
    let mut remaining = frames * CHANNELS;
    while remaining > 0 {
        let count = remaining.min(buffer.len());
        let samples = &mut buffer[..count];
        mixer.process(samples);
        for &sample in samples.iter() {
            peak = peak.max(sample.abs());
            wav.write_sample(sample)?;
        }
        remaining -= count;
    }
    wav.finalize()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok((frames as f64 / f64::from(SAMPLE_RATE), peak))
}
