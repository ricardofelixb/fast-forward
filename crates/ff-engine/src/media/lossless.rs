//! Native WAV and FLAC decoding with header-based duration checks.

use std::io::Read;

use hound::{SampleFormat, WavReader};

use super::{Frames, LayoutAndLength, MediaError, Reader, Source};

#[cfg(test)]
mod tests;

pub(super) fn wav(
    source: &Source,
    reader: impl Read,
    verify_samples: bool,
    output: Option<&mut Frames>,
) -> Result<LayoutAndLength, MediaError> {
    let mut wav = WavReader::new(reader).map_err(|e| source.unreadable(e))?;
    let spec = wav.spec();
    let frames = u64::from(wav.duration());
    source.layout(spec.channels, spec.sample_rate)?;
    if spec.bits_per_sample > 32 {
        return Err(source.unreadable("unsupported WAV sample precision"));
    }
    source.length(frames, spec.sample_rate)?;
    if verify_samples {
        if spec.sample_format == SampleFormat::Float {
            read_wave_samples(source, output, spec.channels, frames, wav.samples::<f32>())?;
        } else {
            let scale = scale(u32::from(spec.bits_per_sample));
            let samples = wav
                .samples::<i32>()
                .map(|sample| sample.map(|s| s as f32 * scale));
            read_wave_samples(source, output, spec.channels, frames, samples)?;
        }
    }
    Ok((spec.channels, spec.sample_rate, frames))
}

fn read_wave_samples(
    source: &Source,
    mut output: Option<&mut Frames>,
    channels: u16,
    frames: u64,
    mut samples: impl Iterator<Item = hound::Result<f32>>,
) -> Result<(), MediaError> {
    let mut next = || {
        let sample = samples
            .next()
            .ok_or_else(|| source.unreadable("truncated WAV"))?
            .map_err(|e| source.unreadable(e))?;
        if !sample.is_finite() {
            return Err(source.unreadable("non-finite WAV sample"));
        }
        Ok(sample.clamp(-1.0, 1.0))
    };
    for _ in 0..frames {
        let left = next()?;
        let right = if channels == 1 { left } else { next()? };
        if let Some(output) = output.as_deref_mut() {
            output.push([left, right]);
        }
    }
    Ok(())
}

pub(super) fn flac(
    source: &Source,
    reader: Reader,
    verify_samples: bool,
    mut output: Option<&mut Frames>,
) -> Result<LayoutAndLength, MediaError> {
    let mut flac = claxon::FlacReader::new(reader).map_err(|e| source.unreadable(e))?;
    let spec = flac.streaminfo();
    let channels = u16::try_from(spec.channels).map_err(|e| source.unreadable(e))?;
    let rate = spec.sample_rate;
    source.layout(channels, rate)?;
    if let Some(frames) = spec.samples {
        source.length(frames, rate)?;
        if !verify_samples {
            return Ok((channels, rate, frames));
        }
    }
    let mut frames = 0;
    let mut blocks = flac.blocks();
    let mut buffer = Vec::new();
    let scale = scale(spec.bits_per_sample);
    while let Some(block) = blocks
        .read_next_or_eof(buffer)
        .map_err(|e| source.unreadable(e))?
    {
        frames += u64::from(block.duration());
        source.length(frames, rate)?;
        if block.channels() != spec.channels {
            return Err(source.unreadable("FLAC block disagrees with the stream channel count"));
        }
        if let Some(output) = output.as_deref_mut() {
            let left = block.channel(0);
            let right = block.channel(u32::from(channels - 1));
            output.extend(left.iter().zip(right).map(|(&l, &r)| {
                [
                    (l as f32 * scale).clamp(-1.0, 1.0),
                    (r as f32 * scale).clamp(-1.0, 1.0),
                ]
            }));
        }
        buffer = block.into_buffer();
    }
    if spec.samples.is_some_and(|declared| declared != frames) {
        return Err(source.unreadable("FLAC audio disagrees with the declared duration"));
    }
    Ok((channels, rate, frames))
}

fn scale(bits: u32) -> f32 {
    // Decoder headers restrict integer precision to at most 32 bits.
    ((1_u32 << bits.saturating_sub(1)) as f32).recip()
}
