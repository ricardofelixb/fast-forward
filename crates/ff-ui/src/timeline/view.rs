//! Beat geometry shared by the ruler and clip lanes.

use egui::{Rect, pos2};
use ff_core::{Clip, Ticks};

/// Horizontal scale and scroll of the arrangement.
#[derive(Clone, Copy, Debug)]
pub struct View {
    cell_width: f32,
    /// Positive scale in character cells per beat.
    pub cells_per_beat: f64,
    /// Beat at the left edge.
    pub first_beat: f64,
}

impl View {
    /// Show one character cell per beat, starting at bar one.
    pub const fn new(cell_width: f32) -> Self {
        Self {
            cell_width,
            cells_per_beat: 1.0,
            first_beat: 0.0,
        }
    }

    fn points_per_beat(self) -> f64 {
        f64::from(self.cell_width) * self.cells_per_beat
    }

    /// Map a beat to an x coordinate relative to the left edge.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "egui positions are single precision"
    )]
    pub fn x_of(self, beat: f64) -> f32 {
        ((beat - self.first_beat) * self.points_per_beat()) as f32
    }

    /// Map a local x coordinate to a beat.
    pub fn beat_at(self, x: f32) -> f64 {
        self.first_beat + f64::from(x) / self.points_per_beat()
    }

    /// Return the one-based bar number containing a song beat.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bar numbers are whole and negative beats saturate to bar one"
    )]
    pub fn bar_of(beat: f64) -> u64 {
        ((beat / Ticks::BAR.beats()) as u64).saturating_add(1)
    }

    /// Yield the visible part of each pass in the given lane and mark the first pass.
    pub fn clip_rects(self, clip: &Clip, lane: Rect) -> impl Iterator<Item = (Rect, bool)> {
        let start = clip.start().beats();
        let length = clip.length().beats();
        let x = move |pass| lane.left() + self.x_of(length.mul_add(f64::from(pass), start));
        (0..clip.loops())
            .map_while(move |pass| {
                let left = x(pass);
                (left < lane.right()).then(|| {
                    let right = x(pass + 1);
                    let rect = Rect::from_min_max(
                        pos2(left.max(lane.left()), lane.top()),
                        pos2(right.min(lane.right()), lane.bottom()),
                    );
                    (rect, pass == 0)
                })
            })
            .filter(|(rect, _)| rect.is_positive())
    }
}
