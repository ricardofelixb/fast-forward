//! A kick with a short attack and a settled A1 tail.

use std::path::Path;

pub(super) fn write_kick_wav(path: &Path) {
    let mut kick = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .expect("create kick WAV");
    for frame in 0_u16..31_200 {
        let t = f32::from(frame) / 48_000.0;
        let (hz, gain) = if frame < 960 {
            (390.0, 0.8)
        } else {
            (55.0, 0.5 * (-8.0 * t).exp())
        };
        kick.write_sample(gain * (std::f32::consts::TAU * hz * t).sin())
            .expect("write kick sample");
    }
    kick.finalize().expect("finish kick WAV");
}
