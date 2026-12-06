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

pub(super) fn nearest_swing(
    grid: Ticks,
    start: Ticks,
    range: (Ticks, Option<Ticks>),
    delay: Ticks,
) -> Option<Ticks> {
    let line = nearest_grid(grid, start, range)?;
    let position = if line.remainder(grid.times(2)) == grid {
        line.plus(delay)
    } else {
        line
    };
    range.1.is_none_or(|hi| position < hi).then_some(position)
}

pub(super) fn swing_delay(grid: Ticks, amount: f64) -> Ticks {
    let (numerator, denominator) = percent_ratio(amount);
    grid.scale(numerator, 3 * denominator)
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
