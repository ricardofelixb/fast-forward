use super::Clip;
use crate::Ticks;

pub(super) fn editable_range(clip: &Clip, next_start: Option<Ticks>) -> (Ticks, Option<Ticks>) {
    let end = if clip.loops() > 1 {
        Some(clip.window_end())
    } else {
        next_start
    };
    (clip.start(), end)
}

/// Finds the nearest grid line in the half-open range, breaking ties toward the later line.
pub(super) fn nearest_grid(
    grid: Ticks,
    start: Ticks,
    (lo, hi): (Ticks, Option<Ticks>),
) -> Option<Ticks> {
    let before = start.minus(start.remainder(grid));
    let after = before.plus(grid);
    // The start is already inside the range, so only its two neighbours can be candidates.
    let before = (before >= lo).then_some(before);
    let after = hi.is_none_or(|hi| after < hi).then_some(after);
    match (before, after) {
        (Some(before), Some(after)) if start.minus(before) < after.minus(start) => Some(before),
        (_, Some(after)) => Some(after),
        (before, None) => before,
    }
}
