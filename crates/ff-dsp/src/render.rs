use ff_core::Project;

use crate::{Mixer, SAMPLE_RATE, effects::QUIET, frames};

/// A streaming offline render with fixed or signal-dependent length.
#[derive(Debug)]
pub struct Render {
    mixer: Mixer,
    limit: usize,
    quiet: usize,
    required_quiet: usize,
}

impl Render {
    /// Starts at beat zero with a fixed tail in seconds, or automatic tail behavior.
    pub fn new(project: &Project, tail: Option<f64>) -> Self {
        let mixer = Mixer::new(project);
        let rate = SAMPLE_RATE;
        let limit = frames(
            mixer
                .last_end
                .map_or(0.1, |end| end + tail.unwrap_or(30.0).max(0.0)),
            rate,
        );
        let required_quiet = if mixer.last_end.is_some() && tail.is_none() {
            frames(0.1, rate)
        } else {
            0
        };
        Self {
            mixer,
            limit,
            quiet: 0,
            required_quiet,
        }
    }

    /// Maximum number of frames this render can produce.
    pub fn max_frames(&self) -> usize {
        self.limit
    }

    /// Fills available interleaved stereo frames and returns the number of frames written.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let mut written = 0;
        for frame in out.as_chunks_mut::<2>().0 {
            if self.mixer.frame >= self.limit
                || (self.required_quiet != 0 && self.quiet >= self.required_quiet)
            {
                break;
            }
            *frame = self.mixer.next_frame();
            written += 1;
            if self.required_quiet != 0 && self.mixer.frame > self.mixer.auto_end {
                let quiet = frame.iter().all(|sample| sample.abs() < QUIET);
                let pending = self
                    .mixer
                    .tracks
                    .iter()
                    .any(|track| track.gain != 0.0 && track.patch.pending());
                self.quiet = if quiet && !pending { self.quiet + 1 } else { 0 };
            }
        }
        written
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
