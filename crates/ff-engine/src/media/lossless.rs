//! Native WAV and FLAC decoding with header-based duration checks.

use std::io::{ErrorKind, Read, Seek};

use hound::{SampleFormat, WavReader};

use super::{Frames, LayoutAndLength, MediaError, Reader, Source};

#[cfg(test)]
mod tests;

pub(super) fn wav(
    source: &Source,
    reader: impl Read + Seek,
    verify_samples: bool,
    output: Option<&mut Frames>,
) -> Result<LayoutAndLength, MediaError> {
    let wav = WavReader::new(reader).map_err(|e| source.unreadable(e))?;
    let spec = wav.spec();
    let frames = u64::from(wav.duration());
    source.layout(spec.channels, spec.sample_rate)?;
    if spec.bits_per_sample > 32 {
        return Err(source.unreadable("unsupported WAV sample precision"));
    }
    source.length(frames, spec.sample_rate)?;
    if verify_samples && frames != 0 {
        // Hound stops at the payload and checks its length, but doesn't expose the
        // container width. The data chunk's size field is just before the payload.
        let samples = wav.len();
        let mut reader = wav.into_inner();
        let mut size = [0; 4];
        reader.seek_relative(-4).map_err(|e| source.unreadable(e))?;
        reader
            .read_exact(&mut size)
            .map_err(|e| source.unreadable(e))?;
        let data_len = u32::from_le_bytes(size);
        let bytes_per_sample = data_len / samples;
        let data_len = data_len as usize;
        let channels = spec.channels;
        let scale = scale(u32::from(spec.bits_per_sample));
        // PCM integers are in range after scaling, so only floats need validation and clipping.
        let int24 = |[a, b, c]: [u8; 3]| (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 * scale;
        match (spec.sample_format, bytes_per_sample, spec.bits_per_sample) {
            (SampleFormat::Int, 1, 8) => {
                read_wave_blocks::<1, false>(source, reader, output, channels, data_len, |[a]| {
                    (f32::from(a) - 128.0) * scale
                })
            }
            (SampleFormat::Int, 2, 16) => {
                read_wave_blocks::<2, false>(source, reader, output, channels, data_len, |bytes| {
                    f32::from(i16::from_le_bytes(bytes)) * scale
                })
            }
            (SampleFormat::Int, 3, 24) => {
                read_wave_blocks::<3, false>(source, reader, output, channels, data_len, int24)
            }
            // Like hound, read the low three bytes of a padded 24-bit sample.
            (SampleFormat::Int, 4, 24) => read_wave_blocks::<4, false>(
                source,
                reader,
                output,
                channels,
                data_len,
                |[a, b, c, _]| int24([a, b, c]),
            ),
            (SampleFormat::Int, 4, 32) => {
                read_wave_blocks::<4, false>(source, reader, output, channels, data_len, |bytes| {
                    i32::from_le_bytes(bytes) as f32 * scale
                })
            }
            (SampleFormat::Float, 4, 32) => read_wave_blocks::<4, true>(
                source,
                reader,
                output,
                channels,
                data_len,
                f32::from_le_bytes,
            ),
            (_, 5.., _) => Err(source.unreadable(hound::Error::TooWide)),
            _ => Err(source.unreadable(hound::Error::Unsupported)),
        }?;
    }
    Ok((spec.channels, spec.sample_rate, frames))
}

fn read_wave_blocks<const WIDTH: usize, const FLOAT: bool>(
    source: &Source,
    mut reader: impl Read,
    mut output: Option<&mut Frames>,
    channels: u16,
    mut remaining: usize,
    sample: impl Fn([u8; WIDTH]) -> f32,
) -> Result<(), MediaError> {
    let frame_bytes = WIDTH * usize::from(channels);
    let mut buffer = vec![0; (128 * 1024 / frame_bytes * frame_bytes).min(remaining)];
    while remaining != 0 {
        let len = remaining.min(buffer.len());
        let bytes = &mut buffer[..len];
        reader.read_exact(bytes).map_err(|error| {
            if error.kind() == ErrorKind::UnexpectedEof {
                source.unreadable("Failed to read enough bytes.")
            } else {
                source.unreadable(error)
            }
        })?;
        let (samples, _) = bytes.as_chunks::<WIDTH>();
        let mut push = |mut frame: [f32; 2]| {
            if FLOAT {
                if !frame.into_iter().all(f32::is_finite) {
                    return Err(source.unreadable("non-finite WAV sample"));
                }
                frame = frame.map(|s| s.clamp(-1.0, 1.0));
            }
            if let Some(output) = output.as_deref_mut() {
                output.push(frame);
            }
            Ok(())
        };
        if channels == 1 {
            for &mono in samples {
                push([sample(mono); 2])?;
            }
        } else {
            let (stereo, _) = samples.as_chunks::<2>();
            for &[left, right] in stereo {
                push([sample(left), sample(right)])?;
            }
        }
        remaining -= len;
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
