use std::collections::VecDeque;

use ff_core::{CommandError, Pitch, Project, Ticks, Track};

use crate::{
    AudioPool, Master, Mixer, SAMPLE_RATE, Scope,
    automation::song_block_end,
    clash::{self, ClashReading},
    effects::{QUIET, Stereo},
    frames,
    measure::{self, Measurement},
    spectrum::{self, HOP, MonoFrames, Spectrum, SpectrumReading, ThirdOctaves, WINDOW},
};

/// A streaming offline render with fixed or signal-dependent length.
#[derive(Debug)]
pub struct Render {
    mixer: Mixer,
    rate: u32,
    beat_range: (f64, f64),
    start: usize,
    limit: usize,
    quiet_start: usize,
    quiet: usize,
    required_quiet: usize,
    latency: usize,
    pending: VecDeque<bool>,
    min_limiter_gain: f64,
    block_end: Option<usize>,
    cutoff: Option<usize>,
}

/// A bar's accumulated signal levels. Bars can be combined without retaining audio.
#[derive(Clone, Copy, Debug, Default)]
pub struct BarLevels {
    frames: usize,
    squares: f64,
    peak: f64,
    mono_squares: f64,
    low_squares: f64,
}

impl BarLevels {
    fn push(&mut self, samples: &[f32]) {
        let stereo = samples.as_chunks::<2>().0;
        self.frames += stereo.len();
        for &[left, right] in stereo {
            let [l, r] = [left, right].map(f64::from);
            self.squares += (l * l).midpoint(r * r);
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.mono_squares += f64::from(left.midpoint(right)).powi(2);
        }
    }

    /// Includes another bar, weighting its power by its frame count.
    pub fn include(&mut self, bar: Self) {
        self.frames += bar.frames;
        self.squares += bar.squares;
        self.peak = self.peak.max(bar.peak);
        self.mono_squares += bar.mono_squares;
        self.low_squares += bar.low_squares;
    }

    /// Stereo RMS, in dBFS as in `measure`, or none for silence.
    pub fn rms_dbfs(self) -> Option<f64> {
        (self.squares > 0.0).then(|| 10.0 * (self.squares / self.frames as f64).log10())
    }

    /// Highest sample magnitude, in dBFS, or none for silence.
    pub fn peak_dbfs(self) -> Option<f64> {
        (self.peak > 0.0).then(|| 20.0 * self.peak.log10())
    }

    /// Absolute mono level of the 20–80 Hz bands, referenced to a full-scale sine.
    pub fn low_dbfs(self) -> Option<f64> {
        spectrum::level(self.low_squares / self.frames.max(1) as f64)
    }

    /// Level of the 20–80 Hz bands relative to full-band mono power, as in `spectrum`.
    pub fn low_db(self) -> Option<f64> {
        let full_dbfs = spectrum::level(self.mono_squares / self.frames.max(1) as f64);
        self.low_dbfs().zip(full_dbfs).map(|(low, full)| low - full)
    }
}

impl Render {
    /// Starts at beat zero with a fixed tail in seconds, or automatic tail behavior.
    pub fn new(project: &Project, tail: Option<f64>) -> Self {
        Self::range(project, Ticks::ZERO, None, tail, SAMPLE_RATE)
    }

    /// Plays from beat zero but retains only audio from `from` through `to` and its tail.
    /// Notes still held at `to` are released there and no new voices start in the tail.
    ///
    /// # Panics
    /// Panics if `rate` is not 44100, 48000 or 96000 Hz.
    pub fn range(
        project: &Project,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
    ) -> Self {
        Self::build(
            project,
            Scope::Mix,
            from,
            to,
            tail,
            rate,
            &AudioPool::default(),
        )
    }

    /// Renders one track with its patch, inserts and gain, even when muted.
    /// External detector sources do not enter or extend the render.
    /// Range and tail use the same rules as [`Self::range`].
    ///
    /// # Errors
    /// Returns an error if `track` is not a project track ID.
    ///
    /// # Panics
    /// Panics if `rate` is not 44100, 48000 or 96000 Hz.
    pub fn track_range(
        project: &Project,
        track: &str,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
    ) -> Result<Self, CommandError> {
        Self::with_audio(
            project,
            &AudioPool::default(),
            Some(track),
            from,
            to,
            tail,
            rate,
        )
    }

    /// Renders one return with its audible sends, without the master bus.
    /// Range and tail use the same rules as [`Self::range`].
    ///
    /// # Errors
    /// Returns an error if `ret` is not a project return ID.
    ///
    /// # Panics
    /// Panics if `rate` is not 44100, 48000 or 96000 Hz.
    pub fn return_range(
        project: &Project,
        ret: &str,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
    ) -> Result<Self, CommandError> {
        Self::return_with_audio(project, &AudioPool::default(), ret, from, to, tail, rate)
    }

    /// Renders the wet signal of one return, fed by audible tracks after inserts and strip.
    /// External detector sources without an audible send do not enter or extend the render.
    ///
    /// # Errors
    /// Returns an error if `ret` is not a project return ID.
    ///
    /// # Panics
    /// Panics if `rate` is not 44100, 48000 or 96000 Hz.
    pub fn return_with_audio(
        project: &Project,
        pool: &AudioPool,
        ret: &str,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
    ) -> Result<Self, CommandError> {
        Ok(Self::build(
            project,
            Scope::Return(project.return_bus(ret)?),
            from,
            to,
            tail,
            rate,
            pool,
        ))
    }

    /// Renders notes and audio clips with inserts, optionally isolating one track.
    /// An isolated track bypasses mute and solo, while its detectors still read their sources.
    ///
    /// # Errors
    /// Returns an error if `track` is supplied and is not a project track ID.
    ///
    /// # Panics
    /// Panics if `rate` is not 44100, 48000 or 96000 Hz.
    pub fn with_audio(
        project: &Project,
        pool: &AudioPool,
        track: Option<&str>,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
    ) -> Result<Self, CommandError> {
        let scope = track
            .map(|id| project.track(id).map(|track| Scope::Track(track, None)))
            .transpose()?
            .unwrap_or(Scope::Mix);
        Ok(Self::build(project, scope, from, to, tail, rate, pool))
    }

    /// Renders one receive pitch on a kit track at the measurement sample rate.
    /// Pass a track from `project` and a pad note from its kit.
    /// Range, tail and strip processing follow [`Self::track_range`].
    ///
    /// # Errors
    /// Returns an error if no note for the pad overlaps the requested beat range.
    pub fn pad_with_audio(
        project: &Project,
        pool: &AudioPool,
        track: &Track,
        pad: Pitch,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
    ) -> Result<Self, CommandError> {
        let render = Self::build(
            project,
            Scope::Track(track, Some(pad)),
            from,
            to,
            tail,
            SAMPLE_RATE,
            pool,
        );
        // The schedule already excludes notes that start at or after `to`.
        if render
            .mixer
            .last_end
            .is_none_or(|end| frames(end, render.rate) <= render.start)
        {
            return Err(CommandError::new(
                "no_pad_notes",
                format!(
                    "No notes for pad {} on {} in the requested range.",
                    pad.midi(),
                    track.id()
                ),
                "Choose a beat range that overlaps a note for this pad.",
            ));
        }
        Ok(render)
    }

    fn build(
        project: &Project,
        scope: Scope<'_>,
        from: Ticks,
        to: Option<Ticks>,
        tail: Option<f64>,
        rate: u32,
        pool: &AudioPool,
    ) -> Self {
        assert!(
            matches!(rate, 44_100 | 48_000 | 96_000),
            "unsupported sample rate"
        );
        let seconds_per_beat = 60.0 / project.tempo();
        let cutoff = to.map(|beat| beat.beats() * seconds_per_beat);
        let mixer = Mixer::at_rate(project, rate, cutoff, scope, pool, false);
        let end = cutoff.or(mixer.last_end);
        let first_beat = from.beats();
        let last_beat = to.map_or_else(
            || end.map_or(first_beat, |s| (s / seconds_per_beat).max(first_beat)),
            Ticks::beats,
        );
        let limit = frames(
            end.map_or(0.1, |end| end + tail.unwrap_or(30.0).max(0.0)),
            rate,
        );
        let required_quiet = if end.is_some() && tail.is_none() {
            frames(0.1, rate)
        } else {
            0
        };
        let latency = mixer.master.as_ref().map_or(0, Master::latency);
        let cutoff = cutoff.map(|seconds| frames(seconds, rate));
        let hosted = mixer
            .tracks
            .iter()
            .flatten()
            .any(|track| track.hosted.is_some());
        Self {
            quiet_start: mixer.auto_end.max(cutoff.unwrap_or(0)),
            mixer,
            rate,
            beat_range: (first_beat, last_beat),
            start: frames(first_beat * seconds_per_beat, rate),
            limit,
            quiet: 0,
            required_quiet,
            latency,
            pending: vec![false; if required_quiet == 0 { 0 } else { latency }].into(),
            min_limiter_gain: 1.0,
            block_end: hosted.then_some(0),
            cutoff,
        }
    }

    /// Creates fresh CLAP processors for routed inserts, returns fed by routed tracks,
    /// and routed or detector-only instruments.
    ///
    /// # Errors
    /// Returns the track or return, descriptor ID and, for effects, effect ID if preparation fails.
    pub fn prepare_plugins(mut self) -> Result<Self, CommandError> {
        for track in self.mixer.tracks.iter_mut().flatten() {
            if let Some(hosted) = &mut track.hosted {
                hosted.prepare(self.rate)?;
            }
            track.inserts.prepare_offline(self.rate)?;
        }
        for (index, ret) in self.mixer.returns.iter_mut().enumerate() {
            if let Some(ret) = ret
                && self
                    .mixer
                    .tracks
                    .iter()
                    .flatten()
                    .any(|track| track.routed && track.sends.feeds(index))
            {
                ret.effects.prepare_offline(self.rate)?;
            }
        }
        self.mixer.master_effects.prepare_offline(self.rate)?;
        Ok(self)
    }

    /// Returns the start and end beats before any tail or padding.
    pub fn beat_range(&self) -> (f64, f64) {
        self.beat_range
    }

    /// Caps the remaining release tail of an explicitly bounded render.
    #[must_use]
    pub fn cap_tail(mut self, seconds: f64) -> Self {
        if let Some(cutoff) = self.cutoff {
            self.limit = self
                .limit
                .min(cutoff.saturating_add(frames(seconds, self.rate)));
        }
        self
    }

    /// Largest limiter attenuation in dB, expressed like a gain change.
    pub fn limiter_reduction_db(&self) -> f64 {
        20.0 * self.min_limiter_gain.log10()
    }

    /// Measures the remaining audio of a native-only render without keeping all samples.
    ///
    /// # Panics
    /// Panics if a participating track has an unprepared or failing CLAP instrument or insert.
    /// Use [`Self::prepare_plugins`] and [`Self::try_measure`] for hosted plugins.
    pub fn measure(self) -> Measurement {
        self.try_measure()
            .expect("native-only measurement has no hosted plugins")
    }

    /// Measures the remaining audio of a render that may include prepared CLAP plugins.
    ///
    /// # Errors
    /// Returns the track or return, descriptor ID and, for effects, effect ID on a CLAP failure.
    pub fn try_measure(self) -> Result<Measurement, CommandError> {
        self.try_measure_while(|| true)
    }

    /// Like [`Self::try_measure`], checking for cancellation between buffers
    /// and during pre-roll. Never reports a partial measurement.
    ///
    /// # Errors
    /// Returns a CLAP error or `render_cancelled` if `current` returns false.
    pub fn try_measure_while(
        mut self,
        current: impl Fn() -> bool,
    ) -> Result<Measurement, CommandError> {
        let rate = self.rate;
        self.min_limiter_gain = 1.0;
        let mut measurement = measure::render(&mut self, rate, &current)?;
        measurement.limiter_reduction_db = self.limiter_reduction_db();
        Ok(measurement)
    }

    /// Reads third-octave levels of the remaining audio without keeping all samples.
    ///
    /// # Errors
    /// Returns the track or return, descriptor ID and, for effects, effect ID on a CLAP failure.
    pub fn try_spectrum(mut self) -> Result<SpectrumReading, CommandError> {
        let rate = self.rate;
        spectrum::render(&mut self, rate)
    }

    /// Reads a fresh render in 4/4 bars aligned to beat zero, without a tail.
    /// The first and last bars may be partial. Pass the mix's end beat for every
    /// isolated render so a track's release and any silence count over the same range.
    /// Only ask for low-band readings on the mix.
    ///
    /// # Errors
    /// Returns the track or return, descriptor ID and, for effects, effect ID on a CLAP failure.
    pub fn try_bar_levels(
        mut self,
        end: f64,
        low_end: bool,
    ) -> Result<Vec<BarLevels>, CommandError> {
        let (start, _) = self.beat_range;
        let rate = self.rate;
        let seconds_per_beat = 60.0 / self.mixer.tempo;
        let at = |beat| frames(beat * seconds_per_beat, rate);
        self.limit = at(end);
        self.required_quiet = 0;
        let mut fft = low_end.then(|| {
            (
                Spectrum::new(WINDOW),
                ThirdOctaves::new(WINDOW, rate),
                MonoFrames::new(),
            )
        });
        let mut buffer = vec![0.0; HOP * 2];
        let mut bars = Vec::new();
        let span = Ticks::BAR.beats();
        let mut boundary = (start / span).floor() * span + span;
        let mut first = self.start;
        while first < self.limit {
            let stop = at(boundary).min(self.limit);
            let mut remaining = stop - first;
            let mut bar = BarLevels::default();
            let mut read = |buffer: &mut [f32]| {
                let samples = (buffer.len() / 2).min(remaining) * 2;
                let count = self.try_read(&mut buffer[..samples])?;
                remaining -= count;
                bar.push(&buffer[..count * 2]);
                Ok(count)
            };
            if let Some((spectrum, bands, windows)) = &mut fft {
                // Pad each bar like a standalone spectrum, so its neighbours
                // cannot leak low-end energy across the boundary.
                windows.restart();
                let mut sum = 0.0;
                while let Some((mono, _)) = windows.advance(&mut read)? {
                    sum += bands.low_power(spectrum.powers(mono));
                }
                bar.low_squares = sum * HOP as f64;
            } else {
                while read(&mut buffer)? != 0 {}
            }
            bars.push(bar);
            first = stop;
            boundary += span;
        }
        Ok(bars)
    }

    /// Compares the remaining audio of two renders, aligning their first samples.
    /// Use the same start beat for both and a zero tail to cut at an explicit end.
    /// Without explicit ends, both stop at the later natural end, without a tail.
    ///
    /// # Errors
    /// Returns an error for mismatched sample rates or a failing CLAP plugin.
    pub fn try_clash(mut self, mut other: Self) -> Result<ClashReading, CommandError> {
        let rate = self.rate;
        if rate != other.rate {
            return Err(CommandError::new(
                "cli_error",
                "Cannot compare renders at different sample rates.",
                "Render both sources at the same rate.",
            ));
        }
        if self.cutoff.is_none() && other.cutoff.is_none() {
            let end = self
                .mixer
                .last_end
                .unwrap_or(0.0)
                .max(other.mixer.last_end.unwrap_or(0.0));
            self.limit = frames(end, rate);
            other.limit = self.limit;
            self.required_quiet = 0;
            other.required_quiet = 0;
        }
        clash::render(&mut self, &mut other, rate)
    }

    /// Maximum number of frames this render can produce.
    pub fn max_frames(&self) -> usize {
        self.limit.saturating_sub(self.start)
    }

    /// Fills available interleaved stereo frames from a native-only render.
    ///
    /// # Panics
    /// Panics if a participating track has an unprepared or failing CLAP instrument or insert.
    /// Use [`Self::prepare_plugins`] and [`Self::try_read`] for hosted plugins.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        self.try_read(out)
            .expect("native-only render has no hosted plugins")
    }

    /// Fills interleaved stereo frames, returning the number written.
    ///
    /// # Errors
    /// Returns the track or return, descriptor ID and, for effects, effect ID on a CLAP failure.
    /// Discard the render on failure.
    pub fn try_read(&mut self, out: &mut [f32]) -> Result<usize, CommandError> {
        self.try_read_while(out, &|| true)
    }

    pub(super) fn try_read_while(
        &mut self,
        out: &mut [f32],
        current: &impl Fn() -> bool,
    ) -> Result<usize, CommandError> {
        let check = || {
            if current() {
                Ok(())
            } else {
                Err(CommandError::new(
                    "render_cancelled",
                    "Measurement cancelled.",
                    "Start a new measurement.",
                ))
            }
        };
        check()?;
        if self.mixer.frame == 0
            && let Some(error) = self
                .mixer
                .tracks
                .iter()
                .flatten()
                .find_map(|track| track.inserts.unprepared())
        {
            return Err(error);
        }
        if self.start >= self.limit {
            return Ok(0);
        }
        // Discard the lookahead's initial silence, then pre-roll to the range start.
        while self.mixer.frame < self.latency {
            self.advance()?;
        }
        while self.mixer.frame - self.latency < self.start {
            if self.mixer.frame.is_multiple_of(measure::WINDOW) {
                check()?;
            }
            if self.next_frame()?.is_none() {
                return Ok(0);
            }
        }
        let mut written = 0;
        for frame in out.as_chunks_mut::<2>().0 {
            let Some(sample) = self.next_frame()? else {
                break;
            };
            *frame = sample;
            if let Some(master) = &self.mixer.master {
                self.min_limiter_gain = self.min_limiter_gain.min(master.limiter_gain());
            }
            written += 1;
        }
        Ok(written)
    }

    fn next_frame(&mut self) -> Result<Option<Stereo>, CommandError> {
        if self.mixer.frame - self.latency >= self.limit
            || (self.required_quiet != 0 && self.quiet >= self.required_quiet)
        {
            return Ok(None);
        }
        let (frame, pending) = self.advance()?;
        if self.required_quiet != 0 && self.mixer.frame - self.latency > self.quiet_start {
            let quiet = frame.iter().all(|sample| sample.abs() < QUIET);
            self.quiet = if quiet && !pending { self.quiet + 1 } else { 0 };
        }
        Ok(Some(frame))
    }

    fn advance(&mut self) -> Result<(Stereo, bool), CommandError> {
        let start = self.mixer.frame;
        if self.block_end == Some(start) {
            // A block must not process an event beyond the earliest possible quiet stop.
            let quiet_end = if self.required_quiet == 0 {
                usize::MAX
            } else {
                start
                    .max(self.quiet_start.saturating_add(self.latency))
                    .saturating_add(self.required_quiet - self.quiet)
            };
            let end = [
                self.start,
                self.cutoff.unwrap_or(self.limit),
                self.limit,
                self.limit.saturating_add(self.latency),
                quiet_end,
            ]
            .into_iter()
            .filter(|&boundary| boundary > start)
            .fold(song_block_end(start), usize::min);
            for hosted in self
                .mixer
                .tracks
                .iter_mut()
                .flatten()
                .filter_map(|track| track.hosted.as_mut())
            {
                hosted.refill(start, end, self.mixer.tempo, self.mixer.frames_per_beat)?;
            }
            self.block_end = Some(end);
        }
        // Flush the master with silence past the export boundary, so its
        // interpolator sees the same ending the rendered file will have.
        let frame = self.mixer.mix_frame(
            start,
            self.mixer.frame_time(start, true),
            start >= self.limit,
            self.mixer.offline_hold_due(start),
        )?;
        let pending = self.required_quiet != 0
            && self.mixer.frame > self.quiet_start
            && (self
                .mixer
                .tracks
                .iter()
                .flatten()
                .any(|track| track.pending(start))
                || self
                    .mixer
                    .returns
                    .iter()
                    .flatten()
                    .any(crate::ReturnMixer::pending)
                || self.mixer.master_effects.pending());
        // Check for effect tails at the same point in time as the delayed audio.
        let pending = if let Some(delayed) = self.pending.pop_front() {
            self.pending.push_back(pending);
            delayed
        } else {
            pending
        };
        Ok((frame, pending))
    }
}

/// Renders a native-only project from beat zero at 48 kHz into interleaved stereo samples.
///
/// # Panics
/// Panics if a participating track uses a CLAP instrument or insert.
/// Use [`Render::prepare_plugins`] and [`Render::try_read`] for hosted plugins.
///
/// ```
/// let project = ff_core::Project::new("empty");
/// let audio = ff_dsp::render(&project, None);
/// assert_eq!(audio.len(), 4_800 * 2);
/// ```
pub fn render(project: &Project, tail: Option<f64>) -> Vec<f32> {
    let mut render = Render::new(project, tail);
    let mut audio = Vec::new();
    let mut buffer = [0.0; 2048];
    loop {
        let written = render.read(&mut buffer);
        if written == 0 {
            return audio;
        }
        audio.extend_from_slice(&buffer[..written * 2]);
    }
}
