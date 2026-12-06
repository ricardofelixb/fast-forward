/// A clip's stereo PCM at one sample rate, with samples in -1..=1.
#[derive(Clone, Debug)]
pub struct Pcm {
    /// Frames per second. Must be positive.
    pub rate: u32,
    /// Left and right samples for each frame.
    pub frames: Box<[[f32; 2]]>,
}

impl Pcm {
    /// Returns the duration in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.rate)
    }
}
