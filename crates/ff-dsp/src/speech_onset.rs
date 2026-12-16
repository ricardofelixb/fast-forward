//! Owner-side phrase detection. The filter state and hop summaries require no PCM window.

use crate::eq::biquad::{Coefficients, Section};

/// Speech passband in Hz.
pub const BAND_HZ: [u32; 2] = [300, 3400];
/// Required time above threshold within a 200 ms candidate.
pub const MIN_SPEECH_MS: u32 = 120;
/// Required rise over the adaptive floor.
pub const RISE_DB: f64 = 12.0;
/// Absolute in-band level required for an onset.
pub const MIN_LEVEL_DBFS: f64 = -55.0;
/// Minimum interval between accepted phrases.
pub const REFRACTORY_MS: u32 = 1500;
const FLOOR_DBFS: f64 = -100.0;
/// Duration of each envelope hop in milliseconds.
pub const HOP_MS: u32 = 10;
const CANDIDATE_HOPS: usize = 200 / HOP_MS as usize;
const SUB_BAND_EDGES: [u32; 5] = [300, 500, 1000, 2000, 3400];
const SUB_BANDS: usize = SUB_BAND_EDGES.len() - 1;

/// The shared master and mic envelope: Butterworth passband and 10 ms RMS hops.
#[derive(Debug)]
pub struct BandEnvelope {
    filters: [Section; 2],
    hop: u32,
    samples: u32,
    energy: f64,
    sub_filters: [[Section; 2]; SUB_BANDS],
    sub_energy: [f64; SUB_BANDS],
}

/// Broadband RMS and the fraction of energy in each sub-band. No waveform is retained.
#[derive(Clone, Copy, Debug)]
pub struct BandHop {
    /// In-band RMS in dBFS.
    pub level_dbfs: f64,
    balance: [f64; SUB_BANDS],
}

impl BandHop {
    /// Compares the shape after removing a constant playback-to-mic level difference.
    pub fn resembles(self, reference: Self, gain_db: f64) -> bool {
        (self.level_dbfs - reference.level_dbfs - gain_db).abs() <= 6.0
            && self
                .balance
                .iter()
                .zip(reference.balance)
                .map(|(mic, master)| (mic - master).abs())
                .sum::<f64>()
                <= 0.36
    }
}

impl BandEnvelope {
    /// Creates a fresh envelope for a stream rate.
    pub fn new(rate: u32) -> Self {
        let filter = |hz, high| {
            let rate = f64::from(rate.max(2));
            Section::new(Some(Coefficients::butterworth(
                f64::from(hz).min(rate * 0.49),
                rate,
                high,
            )))
        };
        Self {
            filters: [filter(BAND_HZ[0], true), filter(BAND_HZ[1], false)],
            hop: (rate / (1000 / HOP_MS)).max(1),
            samples: 0,
            energy: 0.0,
            sub_filters: std::array::from_fn(|i| {
                [
                    filter(SUB_BAND_EDGES[i], true),
                    filter(SUB_BAND_EDGES[i + 1], false),
                ]
            }),
            sub_energy: [0.0; SUB_BANDS],
        }
    }

    /// Number of samples in a hop at this rate.
    pub const fn hop_frames(&self) -> usize {
        self.hop as usize
    }

    /// Adds one mono sample and returns the band summary at each hop end.
    pub fn push(&mut self, sample: f64) -> Option<BandHop> {
        self.step(sample).1
    }

    fn step(&mut self, sample: f64) -> (f64, Option<BandHop>) {
        let [high, low] = &mut self.filters;
        let band = low.process_mono(high.process_mono(sample));
        self.energy += band * band;
        for ([high, low], energy) in self.sub_filters.iter_mut().zip(&mut self.sub_energy) {
            let value = low.process_mono(high.process_mono(sample));
            *energy += value * value;
        }
        self.samples += 1;
        let hop = (self.samples == self.hop).then(|| self.finish_hop());
        (band.abs(), hop)
    }

    fn finish_hop(&mut self) -> BandHop {
        self.samples = 0;
        let mean = std::mem::take(&mut self.energy) / f64::from(self.hop);
        let energy = std::mem::take(&mut self.sub_energy);
        let total = energy.iter().sum::<f64>().max(f64::MIN_POSITIVE);
        BandHop {
            level_dbfs: (10.0 * mean.log10()).max(FLOOR_DBFS),
            balance: energy.map(|part| part / total),
        }
    }
}

/// Reasons why a mic rise did not produce a phrase.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Rejected {
    /// Not enough time over threshold.
    pub short: u64,
    /// Above the floor but not the absolute level threshold.
    pub quiet: u64,
    /// Matched a corresponding playback rise.
    pub bleed: u64,
    /// A new rise before the required quiet time and minimum interval.
    pub refractory: u64,
}

/// The first crossing in the first qualifying hop, not the decision time.
#[derive(Clone, Copy, Debug)]
pub struct Onset {
    /// Input sample index since the most recent reset.
    pub frame: u64,
    /// Qualifying hop's RMS level.
    pub level_dbfs: f64,
}

#[derive(Debug)]
struct Candidate {
    onset: Onset,
    threshold: f64,
    hops: usize,
    loud: u32,
}

/// Phrase onset detector with a slow-rising noise floor that smooths brief dips.
#[derive(Debug)]
pub struct SpeechOnset {
    band: BandEnvelope,
    rate: u32,
    min_level_dbfs: f64,
    frame: u64,
    floor: Option<f64>,
    crossing: Option<u64>,
    amplitude: f64,
    candidate: Option<Candidate>,
    evidence: [Option<BandHop>; CANDIDATE_HOPS],
    last: Option<u64>,
    quiet_hops: u32,
    quiet_counted: bool,
    rising: bool,
    armed: bool,
    rejected: Rejected,
}

impl SpeechOnset {
    /// Starts with the first full hop as the floor reference.
    pub fn new(rate: u32) -> Self {
        Self {
            band: BandEnvelope::new(rate),
            rate,
            min_level_dbfs: MIN_LEVEL_DBFS,
            frame: 0,
            floor: None,
            crossing: None,
            amplitude: 0.0,
            candidate: None,
            evidence: [None; CANDIDATE_HOPS],
            last: None,
            quiet_hops: 0,
            quiet_counted: false,
            rising: false,
            armed: true,
            rejected: Rejected::default(),
        }
    }

    /// Offsets the absolute gate without changing the noise floor or measured signal.
    /// Set this before feeding samples.
    #[must_use]
    pub fn with_gain_db(mut self, gain_db: f64) -> Self {
        self.min_level_dbfs = MIN_LEVEL_DBFS - gain_db;
        self
    }

    /// Invalidates the envelope and pending candidate on a stream discontinuity.
    pub fn reset(&mut self) {
        *self = Self {
            min_level_dbfs: self.min_level_dbfs,
            rejected: self.rejected,
            ..Self::new(self.rate)
        };
    }

    /// Returns the cumulative counts for this detector.
    pub const fn rejected(&self) -> Rejected {
        self.rejected
    }

    /// Takes the above-threshold summaries for the onset just returned by `push`.
    pub fn take_evidence(&mut self) -> [Option<BandHop>; CANDIDATE_HOPS] {
        std::mem::take(&mut self.evidence)
    }

    /// Records the owner's verdict after comparing with the master envelope.
    pub fn resolve(&mut self, onset: Onset, bleed: bool) {
        self.evidence.fill(None);
        if bleed {
            self.rejected.bleed += 1;
        } else {
            self.last = Some(onset.frame);
        }
    }

    /// Adds one sample, yielding at most one candidate to check against playback.
    pub fn push(&mut self, sample: f32) -> Option<Onset> {
        let (band, hop) = self.band.step(f64::from(sample));
        if band >= self.amplitude && self.crossing.is_none() {
            self.crossing = Some(self.frame);
        }
        self.frame += 1;
        let hop = hop?;
        let level = hop.level_dbfs;
        let frame = self
            .crossing
            .take()
            .unwrap_or_else(|| self.frame - u64::from(self.band.hop));
        let floor = self.floor.unwrap_or(level);
        let min_level = self.min_level_dbfs;
        let threshold = (floor + RISE_DB).max(min_level);
        // A single quiet hop must not drag the floor down for the next several seconds.
        let next_floor =
            (floor + (level - floor) / 8.0).min(floor + 3.0 * f64::from(HOP_MS) / 1000.0);
        self.floor = Some(next_floor);
        self.amplitude = 10.0_f64.powf((next_floor + RISE_DB).max(min_level) / 20.0);
        let was_rising = std::mem::replace(&mut self.rising, level >= threshold);
        if level < (floor + 6.0).max(min_level) {
            self.quiet_hops = (self.quiet_hops + 1).min(400 / HOP_MS);
            self.armed |= self.quiet_hops == 400 / HOP_MS;
        } else {
            self.quiet_hops = 0;
        }
        if level < floor + 6.0 {
            self.quiet_counted = false;
        }
        if let Some(candidate) = &mut self.candidate {
            let loud = level >= candidate.threshold;
            self.evidence[candidate.hops] = loud.then_some(hop);
            candidate.hops += 1;
            candidate.loud += u32::from(loud);
            if candidate.hops < CANDIDATE_HOPS {
                return None;
            }
            let candidate = self.candidate.take()?;
            if candidate.loud >= MIN_SPEECH_MS / HOP_MS {
                self.armed = false;
                self.quiet_hops = 0;
                return Some(candidate.onset);
            }
            self.evidence.fill(None);
            self.rejected.short += 1;
        } else if self.rising && !was_rising {
            if !self.armed
                || self.last.is_some_and(|last| {
                    frame - last < u64::from(self.rate) * u64::from(REFRACTORY_MS) / 1000
                })
            {
                self.rejected.refractory += 1;
            } else {
                self.evidence[0] = Some(hop);
                self.candidate = Some(Candidate {
                    onset: Onset {
                        frame,
                        level_dbfs: level,
                    },
                    threshold,
                    hops: 1,
                    loud: 1,
                });
            }
        } else if level < min_level && level >= floor + RISE_DB && !self.quiet_counted {
            self.rejected.quiet += 1;
            self.quiet_counted = true;
        }
        None
    }
}
