//! Tonal WAV fixtures with six harmonics per MIDI note.

use std::{f64::consts::TAU, path::Path};

pub(super) const E_MINOR: &[&[u8]] = &[&[52, 59, 67], &[57, 60, 64], &[59, 62, 66], &[52, 59, 67]];

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fixture durations are positive and short; WAV samples are f32"
)]
pub(super) fn write_chords_wav(
    path: &Path,
    chords: &[&[u8]],
    seconds_per_chord: f64,
    rate: u32,
    cents: f64,
) {
    let mut wav = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .expect("create chord WAV");
    let frames = (seconds_per_chord * f64::from(rate)).round() as u32;
    for chord in chords {
        let steps: Vec<_> = chord
            .iter()
            .map(|&midi| {
                let hz = 440.0 * 2.0_f64.powf((f64::from(midi) - 69.0 + cents / 100.0) / 12.0);
                TAU * hz / f64::from(rate)
            })
            .collect();
        let gain = 0.3 / chord.len().max(1) as f64;
        for i in 0..frames {
            let fade = (f64::from(i.min(frames - 1 - i)) / (0.005 * f64::from(rate))).min(1.0);
            let sample = steps
                .iter()
                .flat_map(|step| {
                    (1..=6).map(move |n| (step * f64::from(i) * f64::from(n)).sin() / f64::from(n))
                })
                .sum::<f64>();
            let sample = (gain * fade * sample) as f32;
            wav.write_sample(sample).expect("write left sample");
            wav.write_sample(sample).expect("write right sample");
        }
    }
    wav.finalize().expect("finish chord WAV");
}
