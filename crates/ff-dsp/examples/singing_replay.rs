//! Offline detector probe for `tools/singing-score.py`.
#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::{self, BufWriter, Write},
};

use ff_dsp::{HumNoteStream, HumSpan, PitchDetector};

const RATE: u32 = 48_000;
const BLOCK: usize = 64;

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let (Some(input), Some(edges)) = (args.next(), args.next()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: singing_replay PCM.f32 EDGES [TRACE]",
        ));
    };
    let bytes = fs::read(input)?;
    let (samples, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete sample",
        ));
    }
    let pcm: Vec<_> = samples.iter().copied().map(f32::from_le_bytes).collect();
    replay(&pcm, BufWriter::new(fs::File::create(edges)?))?;
    if let Some(trace) = args.next() {
        estimates(&pcm, BufWriter::new(fs::File::create(trace)?))?;
    }
    Ok(())
}

fn replay(pcm: &[f32], mut out: impl Write) -> io::Result<()> {
    let mut stream = HumNoteStream::default();
    for (index, samples) in pcm.chunks(BLOCK).enumerate() {
        let mut result = Ok(());
        stream.push(
            HumSpan {
                generation: 1,
                first_frame: (index * BLOCK) as u64,
                rate: RATE,
                discontinuity: false,
                samples,
            },
            |edge| {
                if result.is_ok() {
                    let kind = if edge.velocity == 0 { "off" } else { "on" };
                    let seconds = edge.frame as f64 / f64::from(RATE);
                    result = writeln!(out, "{kind} {seconds:.6} {}", edge.pitch);
                }
            },
        );
        result?;
    }
    out.flush()
}

fn estimates(pcm: &[f32], mut out: impl Write) -> io::Result<()> {
    let detector = PitchDetector::new(RATE).expect("48 kHz is supported");
    let window = detector.window_frames();
    let hop = detector.hop_frames();
    writeln!(out, "end_seconds,midi,clarity,window_dbfs,newest_hop_dbfs")?;
    for end in (window..=pcm.len()).step_by(hop) {
        if let Some(pitch) = detector.estimate(&pcm[end - window..end]) {
            let midi = 69.0 + 12.0 * (pitch.hz / 440.0).log2();
            let energy: f64 = pcm[end - hop..end]
                .iter()
                .map(|&x| f64::from(x).powi(2))
                .sum();
            let newest = 10.0 * (energy / hop as f64).max(1e-12).log10();
            writeln!(
                out,
                "{:.6},{midi:.3},{:.4},{:.2},{newest:.2}",
                end as f64 / f64::from(RATE),
                pitch.clarity,
                pitch.rms_dbfs
            )?;
        }
    }
    out.flush()
}
