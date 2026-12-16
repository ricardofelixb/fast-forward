use std::{fs::File, io::BufWriter, path::Path};

use anyhow::{Result, bail, ensure};
use ff_core::{Project, Ticks, write_atomic};
use ff_dsp::{AudioPool, Measurement, Render, measure};
use hound::{SampleFormat, WavSpec, WavWriter};
use serde::{Deserialize, Serialize};

const CHANNELS: usize = 2;

pub(crate) struct Options {
    pub(crate) from: Ticks,
    pub(crate) to: Option<Ticks>,
    pub(crate) tail: Option<f64>,
    pub(crate) rate: u32,
    pub(crate) bits: String,
}

/// The file and peak levels written by a render command.
#[derive(Debug, Deserialize, Serialize)]
pub struct WavReport {
    /// Output filename.
    pub file: String,
    /// Audio duration in seconds.
    pub duration_s: f64,
    /// Sample rate in Hz.
    pub rate: u32,
    /// Sample encoding (`16`, `24` or `32f`).
    pub bits: String,
    /// Peak level, or none for silence.
    pub peak_dbfs: Option<f32>,
    /// Number of samples that exceeded the PCM range.
    pub clipped_samples: usize,
}

pub(crate) fn render(
    project: &Project,
    pool: &AudioPool,
    path: &Path,
    opts: Options,
) -> Result<WavReport> {
    let (sample_format, bits_per_sample) = match opts.bits.as_str() {
        "16" => (SampleFormat::Int, 16),
        "24" => (SampleFormat::Int, 24),
        "32f" => (SampleFormat::Float, 32),
        _ => bail!("unsupported WAV sample encoding"),
    };
    let spec = WavSpec {
        channels: 2,
        sample_rate: opts.rate,
        bits_per_sample,
        sample_format,
    };
    let render = Render::with_audio(
        project, pool, None, opts.from, opts.to, opts.tail, opts.rate,
    )?;
    // RIFF stores its byte count in 32 bits. Reserve space for its headers.
    let max_frames = (u32::MAX as usize - 256) / (CHANNELS * usize::from(bits_per_sample / 8));
    ensure!(
        render.max_frames() <= max_frames,
        "the render is too long for a WAV file."
    );
    let mut render = render.prepare_plugins()?;
    let (frames, peak, clipped_samples) =
        write_atomic(path, true, |file| write_samples(file, &mut render, spec))?;
    Ok(WavReport {
        file: path.display().to_string(),
        duration_s: frames as f64 / f64::from(opts.rate),
        rate: opts.rate,
        bits: opts.bits,
        peak_dbfs: (peak > 0.0).then(|| 20.0 * peak.log10()),
        clipped_samples,
    })
}

// Read frames once. Measure exactly the PCM values the consumer will decode.
pub(crate) fn encode_and_measure(
    mut read: impl FnMut(&mut [f32]) -> Result<usize, ff_core::CommandError>,
    path: &Path,
    rate: u32,
    max_frames: usize,
) -> Result<Measurement> {
    let limit = max_frames.min(32 * rate as usize) * CHANNELS;
    let mut samples = Vec::with_capacity(limit);
    write_atomic(path, false, |file| -> Result<()> {
        let mut wav = WavWriter::new(
            BufWriter::new(file),
            WavSpec {
                channels: 2,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )?;
        let mut block = [0.0; 1024 * CHANNELS];
        while samples.len() < limit {
            let len = block.len().min(limit - samples.len());
            let frames = read(&mut block[..len])?;
            if frames == 0 {
                break;
            }
            for &sample in &block[..frames * CHANNELS] {
                let pcm = quantize(sample, 32768);
                wav.write_sample(pcm)?;
                samples.push(pcm as f32 / 32768.0);
            }
        }
        wav.finalize()?;
        Ok(())
    })?;
    Ok(measure(&samples, rate))
}

fn write_samples(
    file: &mut File,
    render: &mut Render,
    spec: WavSpec,
) -> Result<(usize, f32, usize)> {
    let mut wav = WavWriter::new(BufWriter::new(file), spec)?;
    let mut buffer = [0.0; 1024 * CHANNELS];
    let mut peak = 0.0_f32;
    let mut total = 0;
    let mut clipped = 0;
    let scale =
        (spec.sample_format == SampleFormat::Int).then(|| 1_i32 << (spec.bits_per_sample - 1));
    loop {
        let frames = render.try_read(&mut buffer)?;
        if frames == 0 {
            break;
        }
        total += frames;
        for &sample in &buffer[..frames * CHANNELS] {
            if let Some(scale) = scale {
                let pcm = quantize(sample, scale);
                clipped += usize::from(sample.abs() > 1.0);
                peak = peak.max(pcm.abs() as f32 / scale as f32);
                wav.write_sample(pcm)?;
            } else {
                peak = peak.max(sample.abs());
                wav.write_sample(sample)?;
            }
        }
    }
    wav.finalize()?;
    Ok((total, peak, clipped))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "rounded PCM samples fit within i32"
)]
fn quantize(sample: f32, scale: i32) -> i32 {
    let pcm = (f64::from(sample) * f64::from(scale)).round() as i32;
    pcm.clamp(-scale, scale - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_dsp::SAMPLE_RATE;

    #[test]
    fn encode_measures_the_dequantized_counter_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("counter.wav");
        let mut counter = 0_u16;
        let report = encode_and_measure(
            |buffer| {
                for sample in &mut *buffer {
                    counter += 1;
                    *sample = f32::from(counter) / 18001.0;
                }
                Ok(buffer.len() / CHANNELS)
            },
            &path,
            SAMPLE_RATE,
            8000,
        )
        .unwrap();
        assert_eq!(counter, 16000);
        let pcm: Vec<_> = hound::WavReader::open(path)
            .unwrap()
            .samples::<i16>()
            .map(|sample| f32::from(sample.expect("valid PCM")) / 32768.0)
            .collect();
        assert_eq!(report, measure(&pcm, SAMPLE_RATE));
    }
}
