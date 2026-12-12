use super::Clip;
use crate::Ticks;

pub(super) fn editable_range(clip: &Clip, next_start: Option<Ticks>) -> (Ticks, Option<Ticks>) {
    let end = if clip.span() != clip.length() {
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
    range: (Ticks, Option<Ticks>),
) -> Option<Ticks> {
    nearest_swing(grid, start, range, Ticks::ZERO)
}

/// Ranks slots by their grid lines but checks the range against their delayed positions.
pub(super) fn nearest_swing(
    grid: Ticks,
    start: Ticks,
    (lo, hi): (Ticks, Option<Ticks>),
    delay: Ticks,
) -> Option<Ticks> {
    let pair = grid.times(2);
    let position = |line: Ticks| {
        if line.remainder(pair) == grid {
            line.plus(delay)
        } else {
            line
        }
    };
    let since_before = start.remainder(grid);
    let before = start.minus(since_before);
    let before_position = position(before);
    if hi.is_some_and(|hi| before_position >= hi) {
        // Only a delayed odd slot can reach past the end from a line at or before the start.
        // Later slots are even farther out, so try the previous (even) line.
        let previous = before.minus(grid);
        return (previous >= lo).then_some(previous);
    }
    let after_position = position(before.plus(grid));
    let before = (lo <= before_position).then_some(before_position);
    let after = hi
        .is_none_or(|hi| after_position < hi)
        .then_some(after_position);
    match (before, after) {
        (Some(before), Some(_)) if since_before < grid.minus(since_before) => Some(before),
        (_, Some(after)) => Some(after),
        (before, None) => before,
    }
}

pub(super) fn swing_delay(grid: Ticks, amount: f64) -> Ticks {
    let (numerator, denominator) = percent_ratio(amount);
    // A whole-tick delay must stay strictly below half a step to keep the same nearest line.
    let limit = grid.scale(1, 2).minus(Ticks::ONE);
    grid.scale(numerator, 3 * denominator).min(limit)
}

pub(super) fn percent_ratio(amount: f64) -> (i128, i128) {
    // A grid step is at most 2^51 ticks, so a smaller percentage cannot move half a tick.
    if amount < 1e-14 {
        return (0, 1);
    }
    // Use the round-trippable decimal so inputs such as 0.7% preserve exact half ticks.
    // The cutoff limits the denominator to 10^32 and the numerator to fewer than 20 digits.
    let decimal = amount.to_string();
    let places = decimal
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    let places = u32::try_from(places).expect("a percent in range has at most 30 decimal places");
    let numerator = decimal
        .replace('.', "")
        .parse()
        .expect("decimal digits fit in i128");
    (numerator, 100 * 10_i128.pow(places))
}
