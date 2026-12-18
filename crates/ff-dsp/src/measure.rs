use ebur128::{EbuR128, Mode};
use ff_core::CommandError;
use serde::{Deserialize, Serialize};

use crate::{
    Render,
    eq::biquad::{BUTTERWORTH_4_Q, Coefficients, Section},
    spectrum::Spectrum,
};

pub(super) const WINDOW: usize = 4096;

/// Levels, brightness and width of interleaved stereo audio.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Measurement {
    /// Duration in seconds, including any tail.
    pub duration_s: f64,
    /// Highest absolute sample in dBFS, or none for silence.
    pub peak_dbfs: Option<f64>,
    /// Highest true peak across both channels in dBTP, or none for silence or an unsupported rate.
    pub true_peak_dbtp: Option<f64>,
    /// True peak minus integrated loudness in dB, when both are available.
    pub plr_db: Option<f64>,
    /// RMS in dBFS across both channels, or none for silence.
    pub rms_dbfs: Option<f64>,
    /// Integrated EBU R128 loudness, or none below the gate or under 400 ms.
    pub lufs: Option<f64>,
    /// Magnitude-weighted mean frequency in Hz, averaged over audible windows.
    pub centroid_hz: Option<f64>,
    /// RMS below 100 Hz relative to full-band RMS, in dB.
    pub low_db: Option<f64>,
    /// RMS from 100 to 500 Hz relative to full-band RMS, in dB.
    pub low_mid_db: Option<f64>,
    /// RMS from 500 Hz to 4 kHz relative to full-band RMS, in dB.
    pub mid_db: Option<f64>,
    /// RMS above 4 kHz relative to full-band RMS, in dB.
    pub high_db: Option<f64>,
    /// Side RMS relative to mid RMS, in dB; none for silence or zero energy in either.
    pub side_to_mid_db: Option<f64>,
    /// Pearson L/R correlation, or none for silence or a constant channel.
    pub phase_correlation: Option<f64>,
    /// Pearson L/R correlation below 120 Hz, with the same rules as full-band correlation.
    pub low_phase_correlation: Option<f64>,
    /// Mono RMS relative to stereo RMS below 120 Hz, floored at −120 dB.
    /// None if the stereo band is silent.
    pub low_mono_loss_db: Option<f64>,
    /// Small-speaker simulation, or none when the simulated output is silent or out of range.
    pub small_speaker: Option<SmallSpeakerMeasurement>,
    /// Number of individual samples at or above full scale in magnitude.
    pub clipped_samples: usize,
    /// Largest limiter attenuation in dB, or zero when not limiting.
    pub limiter_reduction_db: f64,
    /// Whether the peak is below −90 dBFS.
    pub silent: bool,
}

/// Mono fold-down filtered to simulate a small speaker (150 Hz to 5 kHz).
///
/// Sub-band levels are relative to the simulated speaker's RMS, and absent for
/// zero energy or bands wholly above Nyquist. Each edge rolls off at 24 dB/octave.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[expect(
    clippy::struct_field_names,
    reason = "public measurement fields carry their units"
)]
pub struct SmallSpeakerMeasurement {
    /// Simulated speaker RMS relative to the original full-band stereo RMS, in dB.
    pub survival_db: f64,
    /// 150 to 300 Hz, in dB.
    pub upper_bass_db: Option<f64>,
    /// 300 to 800 Hz, in dB.
    pub low_mid_db: Option<f64>,
    /// 800 Hz to 2.5 kHz, in dB.
    pub mid_db: Option<f64>,
    /// 2.5 to 5 kHz, in dB.
    pub presence_db: Option<f64>,
}

/// Measures finite, interleaved stereo samples. An unpaired sample is ignored.
///
/// Brightness uses 4096-frame Hann windows gated at −60 dBFS RMS. For a clip
/// shorter than one window, taper its samples before zero-padding the FFT input.
/// Each channel contributes its own magnitudes.
/// Loudness is absent if the sample rate is unsupported by the EBU R128 meter.
///
/// Bands use second-order Butterworth filters (12 dB/octave per edge) on each
/// channel. The bands overlap near their cutoffs. A band level is absent for
/// silence, zero band energy, or a band wholly above Nyquist.
/// Stereo width uses the difference (side) and sum (mid) of each stereo frame.
///
/// # Panics
/// Panics if `rate` is zero.
pub fn measure(samples: &[f32], rate: u32) -> Measurement {
    let mut meter = Meter::new(rate);
    for window in samples.chunks(WINDOW * 2) {
        let paired = window.len() - window.len() % 2;
        meter.push(&window[..paired]);
    }
    meter.finish()
}

pub(super) fn render(
    render: &mut Render,
    rate: u32,
    current: &impl Fn() -> bool,
) -> Result<Measurement, CommandError> {
    let mut meter = Meter::new(rate);
    let mut buffer = vec![0.0; WINDOW * 2];
    loop {
        let frames = render.try_read_while(&mut buffer, current)?;
        if frames == 0 {
            return Ok(meter.finish());
        }
        meter.push(&buffer[..frames * 2]);
    }
}

struct Meter {
    rate: u32,
    samples: usize,
    peak: f32,
    squares: f64,
    mid_squares: f64,
    side_squares: f64,
    correlation: Correlation,
    bass: Bass,
    small_speaker: SpeakerMeter,
    clipped: usize,
    loudness: Option<EbuR128>,
    spectrum: Spectrum,
    bands: [Option<Band>; 4],
    centroids: f64,
    windows: usize,
}

impl Meter {
    fn new(rate: u32) -> Self {
        assert_ne!(rate, 0, "sample rate must be positive");
        Self {
            rate,
            samples: 0,
            peak: 0.0,
            squares: 0.0,
            mid_squares: 0.0,
            side_squares: 0.0,
            correlation: Correlation::default(),
            bass: Bass::new(f64::from(rate)),
            small_speaker: SpeakerMeter::new(f64::from(rate)),
            clipped: 0,
            loudness: EbuR128::new(2, rate, Mode::I | Mode::TRUE_PEAK).ok(),
            spectrum: Spectrum::new(WINDOW),
            bands: [
                (0.0, 100.0),
                (100.0, 500.0),
                (500.0, 4_000.0),
                (4_000.0, f64::INFINITY),
            ]
            .map(|(low, high)| Band::new(low, high, f64::from(rate))),
            centroids: 0.0,
            windows: 0,
        }
    }

    fn push(&mut self, samples: &[f32]) {
        let first_frame = self.samples / 2;
        self.samples += samples.len();
        let mut squares = 0.0;
        let (frames, _) = samples.as_chunks::<2>();
        for (index, &frame) in frames.iter().enumerate() {
            let stereo = frame.map(f64::from);
            let [left, right] = stereo;
            let weight = ((first_frame + index + 1) as f64).recip();
            self.correlation.push(stereo, weight);
            self.bass.push(stereo, weight);
            let sum = left + right;
            self.small_speaker.push(0.5 * sum);
            self.mid_squares += sum.powi(2);
            self.side_squares += (left - right).powi(2);
            for sample in frame {
                let magnitude = sample.abs();
                self.peak = self.peak.max(magnitude);
                self.clipped += usize::from(magnitude >= 1.0);
                squares += f64::from(sample).powi(2);
            }
        }
        self.squares += squares;
        for band in self.bands.iter_mut().flatten() {
            for &frame in frames {
                band.push(frame.map(f64::from));
            }
        }
        if let Some(loudness) = &mut self.loudness {
            loudness
                .add_frames_f32(samples)
                .expect("measurement windows contain complete stereo frames");
        }
        if (samples.len() == WINDOW * 2 || self.samples == samples.len())
            && squares > samples.len() as f64 * 1e-6
            && let Some(centroid) = self.spectrum.centroid(samples)
        {
            self.centroids += centroid;
            self.windows += 1;
        }
    }

    fn finish(mut self) -> Measurement {
        let duration_s = self.samples as f64 / (2.0 * f64::from(self.rate));
        let peak_dbfs = 20.0 * f64::from(self.peak).log10();
        let silent = peak_dbfs < -90.0;
        let lufs = if silent || duration_s < 0.4 {
            None
        } else {
            self.loudness
                .as_ref()
                .and_then(|meter| meter.loudness_global().ok())
                .filter(|value| value.is_finite())
        };
        let true_peak_dbtp = self
            .loudness
            .as_mut()
            .filter(|_| !silent)
            .and_then(true_peak);
        let plr_db = true_peak_dbtp.zip(lufs).map(|(peak, lufs)| peak - lufs);
        let [low_db, low_mid_db, mid_db, high_db] = self.bands.map(|band| {
            let squares = band?.squares;
            (!silent && squares > 0.0).then(|| 10.0 * (squares / self.squares).log10())
        });
        Measurement {
            duration_s,
            peak_dbfs: (!silent).then_some(peak_dbfs),
            true_peak_dbtp,
            plr_db,
            rms_dbfs: (!silent).then(|| 10.0 * (self.squares / self.samples as f64).log10()),
            lufs,
            centroid_hz: (self.windows != 0).then(|| {
                self.centroids / self.windows as f64 * f64::from(self.rate) / WINDOW as f64
            }),
            low_db,
            low_mid_db,
            mid_db,
            high_db,
            side_to_mid_db: (!silent && self.mid_squares > 0.0 && self.side_squares > 0.0)
                .then(|| 10.0 * (self.side_squares / self.mid_squares).log10()),
            phase_correlation: (!silent).then(|| self.correlation.coefficient()).flatten(),
            low_phase_correlation: (!silent)
                .then(|| self.bass.correlation.coefficient())
                .flatten(),
            low_mono_loss_db: (!silent && self.bass.stereo_squares > 0.0).then(|| {
                (10.0 * (self.bass.mono_squares / self.bass.stereo_squares).log10()).max(-120.0)
            }),
            small_speaker: (!silent)
                .then(|| self.small_speaker.finish(0.5 * self.squares))
                .flatten(),
            clipped_samples: self.clipped,
            limiter_reduction_db: 0.0,
            silent,
        }
    }
}

fn true_peak(meter: &mut EbuR128) -> Option<f64> {
    // Flush the interpolator after reading LUFS: its 48-tap FIR keeps up to
    // 24 input frames at 2× oversampling. Padding must not count toward duration.
    meter.add_frames_f32(&[0.0; 24 * 2]).ok()?;
    let peak = meter.true_peak(0).ok()?.max(meter.true_peak(1).ok()?);
    (peak > 0.0 && peak.is_finite()).then(|| 20.0 * peak.log10())
}

#[derive(Default)]
struct Correlation {
    mean: [f64; 2],
    sums_of_deviations_squared: [f64; 2],
    cross_deviation: f64,
}

impl Correlation {
    fn push(&mut self, [left, right]: [f64; 2], weight: f64) {
        // Welford's update for centred moments, with weight = 1 / frames seen.
        let dl = left - self.mean[0];
        let dr = right - self.mean[1];
        self.mean[0] += dl * weight;
        self.mean[1] += dr * weight;
        self.sums_of_deviations_squared[0] += dl * (left - self.mean[0]);
        self.sums_of_deviations_squared[1] += dr * (right - self.mean[1]);
        self.cross_deviation += dl * (right - self.mean[1]);
    }

    fn coefficient(&self) -> Option<f64> {
        let [left, right] = self.sums_of_deviations_squared;
        (left > 0.0 && right > 0.0)
            .then(|| (self.cross_deviation / (left * right).sqrt()).clamp(-1.0, 1.0))
    }
}

struct Bass {
    lowpass: [Section; 2],
    correlation: Correlation,
    stereo_squares: f64,
    mono_squares: f64,
}

impl Bass {
    fn new(rate: f64) -> Self {
        let coefficients =
            (120.0 < rate * 0.5).then(|| Coefficients::butterworth(120.0, rate, false));
        Self {
            lowpass: [Section::new(coefficients); 2],
            correlation: Correlation::default(),
            stereo_squares: 0.0,
            mono_squares: 0.0,
        }
    }

    fn push(&mut self, frame: [f64; 2], weight: f64) {
        let [first, second] = &mut self.lowpass;
        let [left, right] = second.process(first.process(frame));
        self.correlation.push([left, right], weight);
        self.stereo_squares += left.powi(2).midpoint(right.powi(2));
        self.mono_squares += left.midpoint(right).powi(2);
    }
}

struct SpeakerMeter {
    speaker: Option<MonoBand>,
    bands: [Option<MonoBand>; 4],
}

impl SpeakerMeter {
    fn new(rate: f64) -> Self {
        Self {
            speaker: MonoBand::new(150.0, 5_000.0, rate),
            bands: [
                (150.0, 300.0),
                (300.0, 800.0),
                (800.0, 2_500.0),
                (2_500.0, 5_000.0),
            ]
            .map(|(low, high)| MonoBand::new(low, high, rate)),
        }
    }

    fn push(&mut self, mono: f64) {
        for band in self
            .speaker
            .iter_mut()
            .chain(self.bands.iter_mut().flatten())
        {
            band.push(mono);
        }
    }

    fn finish(self, stereo_squares: f64) -> Option<SmallSpeakerMeasurement> {
        let squares = self.speaker?.squares;
        if squares == 0.0 {
            return None;
        }
        let [upper_bass_db, low_mid_db, mid_db, presence_db] = self.bands.map(|band| {
            let band_squares = band?.squares;
            (band_squares > 0.0).then(|| 10.0 * (band_squares / squares).log10())
        });
        Some(SmallSpeakerMeasurement {
            survival_db: 10.0 * (squares / stereo_squares).log10(),
            upper_bass_db,
            low_mid_db,
            mid_db,
            presence_db,
        })
    }
}

struct MonoBand {
    sections: [Section; 4],
    squares: f64,
}

impl MonoBand {
    fn new(low: f64, high: f64, rate: f64) -> Option<Self> {
        let nyquist = rate * 0.5;
        if low >= nyquist {
            return None;
        }
        let [hp1, hp2] =
            BUTTERWORTH_4_Q.map(|q| Section::new(Some(Coefficients::pass(low, rate, q, true))));
        let [lp1, lp2] = BUTTERWORTH_4_Q.map(|q| {
            Section::new((high < nyquist).then(|| Coefficients::pass(high, rate, q, false)))
        });
        Some(Self {
            sections: [hp1, hp2, lp1, lp2],
            squares: 0.0,
        })
    }

    fn push(&mut self, mono: f64) {
        let filtered = self
            .sections
            .iter_mut()
            .fold(mono, |sample, section| section.process_mono(sample));
        self.squares += filtered * filtered;
    }
}

struct Band {
    highpass: Section,
    lowpass: Section,
    squares: f64,
}

impl Band {
    fn new(low: f64, high: f64, rate: f64) -> Option<Self> {
        let nyquist = rate * 0.5;
        (low < nyquist).then(|| Self {
            highpass: Section::new((low > 0.0).then(|| Coefficients::butterworth(low, rate, true))),
            lowpass: Section::new(
                (high < nyquist).then(|| Coefficients::butterworth(high, rate, false)),
            ),
            squares: 0.0,
        })
    }

    fn push(&mut self, frame: [f64; 2]) {
        let [left, right] = self.lowpass.process(self.highpass.process(frame));
        self.squares += left * left + right * right;
    }
}
