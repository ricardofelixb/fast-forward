use ff_core::{AutomationScale, Lane};

/// Evaluates a lane at an absolute project frame, independent of the render range.
pub(crate) fn value_at_frame(lane: &Lane, frame: usize, frames_per_beat: f64) -> f64 {
    lane.value_at(frame as f64 / frames_per_beat, AutomationScale::Linear)
}
