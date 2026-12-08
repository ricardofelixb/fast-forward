use std::collections::VecDeque;

use ff_core::{CommandError, Pitch, Project, Ticks, Track};

use crate::{
    AudioPool, Master, Mixer, SAMPLE_RATE, Scope,
    effects::{QUIET, Stereo},
    frames,
    measure::{self, Measurement},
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
        Self {
            quiet_start: mixer
                .auto_end
                .max(cutoff.map_or(0, |seconds| frames(seconds, rate))),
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
        }
    }

    /// Returns the start and end beats before any tail or padding.
    pub fn beat_range(&self) -> (f64, f64) {
        self.beat_range
    }

    /// Measures the remaining audio without keeping all the samples in memory.
    pub fn measure(mut self) -> Measurement {
        let rate = self.rate;
        self.min_limiter_gain = 1.0;
        let mut measurement = measure::render(&mut self, rate);
        measurement.limiter_reduction_db = 20.0 * self.min_limiter_gain.log10();
        measurement
    }

    /// Maximum number of frames this render can produce.
    pub fn max_frames(&self) -> usize {
        self.limit.saturating_sub(self.start)
    }

    /// Fills available interleaved stereo frames and returns the number of frames written.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        if self.start >= self.limit {
            return 0;
        }
        // Discard the lookahead's initial silence, then pre-roll to the range start.
        while self.mixer.frame < self.latency {
            self.advance();
        }
        while self.mixer.frame - self.latency < self.start {
            if self.next_frame().is_none() {
                return 0;
            }
        }
        let mut written = 0;
        for frame in out.as_chunks_mut::<2>().0 {
            let Some(sample) = self.next_frame() else {
                break;
            };
            *frame = sample;
            if let Some(master) = &self.mixer.master {
                self.min_limiter_gain = self.min_limiter_gain.min(master.limiter_gain());
            }
            written += 1;
        }
        written
    }

    fn next_frame(&mut self) -> Option<Stereo> {
        if self.mixer.frame - self.latency >= self.limit
            || (self.required_quiet != 0 && self.quiet >= self.required_quiet)
        {
            return None;
        }
        let (frame, pending) = self.advance();
        if self.required_quiet != 0 && self.mixer.frame - self.latency > self.quiet_start {
            let quiet = frame.iter().all(|sample| sample.abs() < QUIET);
            self.quiet = if quiet && !pending { self.quiet + 1 } else { 0 };
        }
        Some(frame)
    }

    fn advance(&mut self) -> (Stereo, bool) {
        let frame = self.mixer.next_frame();
        let pending = self.required_quiet != 0
            && self.mixer.frame > self.quiet_start
            && (self
                .mixer
                .tracks
                .iter()
                .flatten()
                .any(|track| track.pending())
                || self
                    .mixer
                    .returns
                    .iter()
                    .flatten()
                    .any(crate::ReturnMixer::pending));
        // Check for effect tails at the same point in time as the delayed audio.
        let pending = if let Some(delayed) = self.pending.pop_front() {
            self.pending.push_back(pending);
            delayed
        } else {
            pending
        };
        (frame, pending)
    }
}

/// Renders from beat zero at 48 kHz into interleaved stereo samples.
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
