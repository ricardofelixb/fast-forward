use ff_core::CommandError;
use serde::{Deserialize, Serialize};

use crate::{
    Render,
    eq::PEAK_Q,
    spectrum::{CENTRES, MonoFrames, Spectrum, ThirdOctaves, WINDOW, power_dbfs},
};

const FLOOR_POWER: f64 = 0.5e-6; // −60 dBFS with full-scale sine power 0.5
const RELATIVE_POWER: f64 = 0.001; // 30 dB below the loudest band
const MIN_OVERLAP: f64 = 0.25;

/// Simultaneous third-octave energy in two renders, from low to high frequency.
#[derive(Debug, Deserialize, Serialize)]
pub struct ClashReading {
    /// Adjacent clashing bands merged into EQ ranges.
    pub ranges: Vec<ClashRange>,
    /// Every third-octave band, including those with no shared energy.
    pub bands: Vec<BandClash>,
}

/// A single third-octave band's overlap and mean levels during shared frames.
#[derive(Debug, Deserialize, Serialize)]
pub struct BandClash {
    /// Nominal centre frequency in Hz.
    pub hz: f64,
    /// Fraction of active frames where both sources carry energy in this band.
    pub overlap: f64,
    /// Mean level in dBFS for the first source, or none without shared frames.
    pub a_db: Option<f64>,
    /// Mean level in dBFS for the second source, or none without shared frames.
    pub b_db: Option<f64>,
}

/// A contiguous frequency range with overlap of at least 25% in each band.
#[derive(Debug, Deserialize, Serialize)]
pub struct ClashRange {
    /// Lower edge of the first band in Hz.
    pub low_hz: f64,
    /// Upper edge of the last band in Hz.
    pub high_hz: f64,
    /// Geometric centre, rounded to the nearest Hz.
    pub centre_hz: f64,
    /// Suggested EQ quality factor.
    pub q: f64,
    /// Mean overlap of the constituent bands.
    pub overlap: f64,
    /// Power mean of the first source's band levels, in dBFS.
    pub a_db: f64,
    /// Power mean of the second source's band levels, in dBFS.
    pub b_db: f64,
    /// Which source is more than 3 dB louder, if either.
    pub louder: Louder,
}

/// Level comparison for a clashing frequency range.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Louder {
    /// First source is louder.
    A,
    /// Second source is louder.
    B,
    /// The two sources are within 3 dB of one another.
    Even,
}

#[derive(Default)]
struct BandTotals {
    shared: usize,
    power: [f64; 2],
}

impl BandTotals {
    fn mean_power(&self) -> [f64; 2] {
        self.power.map(|power| power / self.shared.max(1) as f64)
    }

    fn overlap(&self, active: usize) -> f64 {
        self.shared as f64 / active.max(1) as f64
    }
}

pub(super) fn render(
    a: &mut Render,
    b: &mut Render,
    rate: u32,
) -> Result<ClashReading, CommandError> {
    let mut spectrum = Spectrum::new(WINDOW);
    let bands = ThirdOctaves::new(WINDOW, rate);
    let (mut a_frames, mut b_frames) = (MonoFrames::new(), MonoFrames::new());
    let mut active = 0;
    let mut totals: [BandTotals; CENTRES.len()] = std::array::from_fn(|_| BandTotals::default());
    loop {
        let (a_frame, b_frame) = (
            a_frames.advance(|out| a.try_read(out))?,
            b_frames.advance(|out| b.try_read(out))?,
        );
        if a_frame.is_none() && b_frame.is_none() {
            break;
        }
        let mut powers = |frame: Option<(&[f32], usize)>| {
            frame.map_or([0.0; CENTRES.len()], |(mono, _)| {
                bands.band_powers(spectrum.powers(mono))
            })
        };
        let (a, b) = (powers(a_frame), powers(b_frame));
        let peak = |powers: &[f64]| powers.iter().copied().fold(0.0, f64::max);
        let (a_peak, b_peak) = (peak(&a), peak(&b));
        if a_peak.max(b_peak) < FLOOR_POWER {
            continue;
        }
        active += 1;
        let threshold = |peak: f64| FLOOR_POWER.max(peak * RELATIVE_POWER);
        let (a_min, b_min) = (threshold(a_peak), threshold(b_peak));
        for ((total, a), b) in totals.iter_mut().zip(a).zip(b) {
            if a >= a_min && b >= b_min {
                total.shared += 1;
                total.power[0] += a;
                total.power[1] += b;
            }
        }
    }
    Ok(ClashReading {
        ranges: ranges(&bands, &totals, active),
        bands: CENTRES
            .into_iter()
            .zip(totals)
            .map(|(hz, total)| {
                let [a_db, b_db] = total
                    .mean_power()
                    .map(|power| (total.shared != 0).then(|| power_dbfs(power)));
                BandClash {
                    hz,
                    overlap: total.overlap(active),
                    a_db,
                    b_db,
                }
            })
            .collect(),
    })
}

fn ranges(bands: &ThirdOctaves, totals: &[BandTotals], active: usize) -> Vec<ClashRange> {
    let clashes = |band: &BandTotals| band.overlap(active) >= MIN_OVERLAP;
    let mut start = 0;
    let mut ranges = Vec::new();
    for run in totals.chunk_by(|a, b| clashes(a) == clashes(b)) {
        let end = start + run.len();
        if clashes(&run[0]) {
            let (low_hz, high_hz) = bands.edges(start, end - 1);
            let centre_hz = (low_hz * high_hz).sqrt().round();
            let q = (centre_hz / (high_hz - low_hz)).clamp(*PEAK_Q.start(), *PEAK_Q.end());
            let count = run.len() as f64;
            let overlap = run.iter().map(|band| band.overlap(active)).sum::<f64>() / count;
            let power = run
                .iter()
                .map(BandTotals::mean_power)
                .fold([0.0; 2], |sum, p| [sum[0] + p[0], sum[1] + p[1]]);
            let [a_db, b_db] = power.map(|p| power_dbfs(p / count));
            let louder = if a_db - b_db > 3.0 {
                Louder::A
            } else if b_db - a_db > 3.0 {
                Louder::B
            } else {
                Louder::Even
            };
            ranges.push(ClashRange {
                low_hz,
                high_hz,
                centre_hz,
                q,
                overlap,
                a_db,
                b_db,
                louder,
            });
        }
        start = end;
    }
    ranges
}
