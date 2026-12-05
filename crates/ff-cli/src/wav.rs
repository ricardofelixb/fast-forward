use std::{fs::File, io::BufWriter, path::Path};

use anyhow::{Result, ensure};
use ff_core::{Project, write_atomic};
use ff_dsp::{Render, SAMPLE_RATE};
use hound::{SampleFormat, WavSpec, WavWriter};

const CHANNELS: usize = 2;

pub(crate) fn render(project: &Project, path: &Path, tail: Option<f64>) -> Result<(f64, f32)> {
    // RIFF stores its byte count in 32 bits. Reserve space for its headers.
    const MAX_FRAMES: usize = (u32::MAX as usize - 256) / (CHANNELS * size_of::<f32>());
    let mut render = Render::new(project, tail);
    ensure!(
        render.max_frames() <= MAX_FRAMES,
        "the render is too long for a WAV file."
    );
    let (frames, peak) = write_atomic(path, true, |file| write_samples(file, &mut render))?;
    Ok((frames as f64 / f64::from(SAMPLE_RATE), peak))
}

fn write_samples(file: &mut File, render: &mut Render) -> Result<(usize, f32)> {
    let spec = WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut wav = WavWriter::new(BufWriter::new(file), spec)?;
    let mut buffer = [0.0; 1024 * CHANNELS];
    let mut peak = 0.0_f32;
    let mut total = 0;
    loop {
        let frames = render.read(&mut buffer);
        if frames == 0 {
            break;
        }
        total += frames;
        for &sample in &buffer[..frames * CHANNELS] {
            peak = peak.max(sample.abs());
            wav.write_sample(sample)?;
        }
    }
    wav.finalize()?;
    Ok((total, peak))
}
