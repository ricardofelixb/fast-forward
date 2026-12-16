use std::io::{self, Cursor, Read, Seek, SeekFrom};

use hound::{Sample, SampleFormat, WavReader, WavSpec, WavSpecEx, WavWriter};

use super::{Source, wav};

fn wave<T: Sample + Copy>(
    channels: u16,
    bits: u16,
    bytes: u16,
    format: SampleFormat,
    samples: &[T],
) -> Vec<u8> {
    let mut data = Vec::new();
    let spec = WavSpec {
        channels,
        sample_rate: 44_100,
        bits_per_sample: bits,
        sample_format: format,
    };
    let mut writer = WavWriter::new_with_spec_ex(
        Cursor::new(&mut data),
        WavSpecEx {
            spec,
            bytes_per_sample: bytes,
        },
    )
    .expect("the fixture uses a supported WAV format");
    for &sample in samples {
        writer
            .write_sample(sample)
            .expect("fixture samples fit their format");
    }
    writer.finalize().expect("fixture data is frame aligned");
    data
}

#[test]
fn wav_samples_match_hound_for_mono_and_stereo() {
    for channels in [1, 2] {
        let check = |data: &[u8], samples: Vec<f32>| {
            let mut output = Vec::new();
            let (count, rate, frames) = wav(
                &Source("fixture.wav".into()),
                Cursor::new(data),
                true,
                Some(&mut output),
            )
            .unwrap();
            assert_eq!(
                (count, rate, frames),
                (channels, 44_100, 8 / u64::from(channels))
            );
            let expected: Vec<_> = samples
                .chunks_exact(usize::from(channels))
                .map(|frame| {
                    let bits = |sample: f32| sample.clamp(-1.0, 1.0).to_bits();
                    [bits(frame[0]), bits(frame[usize::from(channels - 1)])]
                })
                .collect();
            assert_eq!(
                output
                    .into_iter()
                    .map(|frame| frame.map(f32::to_bits))
                    .collect::<Vec<_>>(),
                expected
            );
        };
        for (bits, bytes) in [(8, 1), (16, 2), (24, 3), (24, 4), (32, 4)] {
            let full_scale = 1_i64 << (bits - 1);
            let max = i32::try_from(full_scale - 1).unwrap();
            let min = !max;
            let data = wave(
                channels,
                bits,
                bytes,
                SampleFormat::Int,
                &[min, max, -1, 0, 1, max / 3, min / 3, min + 1],
            );
            let mut hound = WavReader::new(&data[..]).unwrap();
            check(
                &data,
                hound
                    .samples::<i32>()
                    .map(|sample| sample.unwrap() as f32 / full_scale as f32)
                    .collect(),
            );
        }
        let data = wave(
            channels,
            32,
            4,
            SampleFormat::Float,
            &[-2.0_f32, 1.5, -0.0, 0.0, 0.25, -0.125, -1.0, 1.0],
        );
        let mut hound = WavReader::new(&data[..]).unwrap();
        check(&data, hound.samples::<f32>().map(Result::unwrap).collect());
    }
}

#[test]
fn wav_probe_ignores_truncation_and_nonfinite_samples_but_decode_rejects_them() {
    let source = Source("fixture.wav".into());
    let mut truncated = wave(2, 16, 2, SampleFormat::Int, &[0_i16, 1]);
    truncated.pop();
    for (data, reason) in [
        (truncated, "Failed to read enough bytes."),
        (
            wave(2, 32, 4, SampleFormat::Float, &[0.0, f32::NAN]),
            "non-finite WAV sample",
        ),
        (
            wave(2, 32, 4, SampleFormat::Float, &[f32::INFINITY, 0.0]),
            "non-finite WAV sample",
        ),
    ] {
        assert_eq!(
            wav(&source, Cursor::new(&data), false, None).unwrap(),
            (2, 44_100, 1)
        );
        let error = wav(&source, Cursor::new(&data), true, None).unwrap_err();
        assert_eq!(error.0.code(), "unreadable_audio");
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn wav_reads_the_payload_in_blocks() {
    struct CountReads<'a> {
        data: Cursor<&'a [u8]>,
        calls: usize,
    }
    impl Read for CountReads<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            self.data.read(buffer)
        }
    }
    impl Seek for CountReads<'_> {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.data.seek(position)
        }
    }

    let count = 50_001;
    let samples: Vec<_> = (0..count).flat_map(|i| [i, -i]).collect();
    let wave = wave(2, 24, 3, SampleFormat::Int, &samples);
    let mut reader = CountReads {
        data: Cursor::new(&wave),
        calls: 0,
    };
    let mut output = Vec::new();
    wav(
        &Source("blocks.wav".into()),
        &mut reader,
        true,
        Some(&mut output),
    )
    .unwrap();
    assert_eq!(output.len(), samples.len() / 2);
    for (frame, pair) in output.iter().zip(samples.as_chunks::<2>().0) {
        assert_eq!(
            frame.map(f32::to_bits),
            [pair[0], pair[1]].map(|v| (v as f32 / 8_388_608.0).to_bits())
        );
    }
    assert!(
        reader.calls < 128,
        "{} reads for {} bytes",
        reader.calls,
        wave.len()
    );
}
