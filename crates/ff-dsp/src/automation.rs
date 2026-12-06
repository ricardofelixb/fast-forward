use ff_core::{AutomationScale, Block, BlockKind, Lane, Track};

#[derive(Clone, Copy)]
pub(crate) struct AutomationFrame {
    pub(crate) project_frame: usize,
    pub(crate) frames_per_beat: f64,
}

/// Evaluates a lane at an absolute project frame, independent of the render range.
pub(crate) fn value_at_frame(lane: &Lane, time: AutomationFrame, scale: AutomationScale) -> f64 {
    lane.value_at(time.project_frame as f64 / time.frames_per_beat, scale)
}

pub(crate) fn cutoff_lane<'a>(track: &'a Track, block: &Block) -> Option<&'a Lane> {
    if block.kind() != BlockKind::Filter {
        return None;
    }
    track
        .automation()
        .iter()
        .find(|lane| lane.enabled() && lane.target().strip_suffix(".cutoff") == Some(block.id()))
}
