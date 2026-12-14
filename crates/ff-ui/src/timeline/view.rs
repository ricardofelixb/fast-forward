//! Beat geometry shared by the ruler and clip lanes.

use std::sync::Arc;

use egui::{Pos2, Rect, pos2, vec2};
use ff_core::{Clip, Ticks, Track};

/// Which corner fade a handle edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeSide {
    /// The leading fade on the first pass.
    In,
    /// The trailing fade on the last pass.
    Out,
}

impl FadeSide {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::In => "Fade in handle",
            Self::Out => "Fade out handle",
        }
    }
}

/// The part of the full clip span under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipPart {
    /// Top header strip of the clip; drags move or duplicate the whole clip.
    TitleStrip,
    /// Waveform or notes area below the title strip; drags select a time range.
    Body,
    /// At the beginning of an audio clip's first pass.
    LeftEdge,
    /// At the end of the last pass.
    RightEdge,
    /// A draggable audio fade handle at the top of the clip.
    Fade(FadeSide),
}

/// What the pointer is over in the arrangement.
#[derive(Clone, Copy, Debug)]
pub enum Hit<'a> {
    /// The time ruler above the tracks.
    Ruler {
        /// One-based bar number.
        bar: u64,
    },
    /// A visible track lane.
    Lane {
        /// Zero-based index in the visible track slice.
        index: usize,
        /// Song beat at the pointer.
        beat: f64,
        /// Clip occupying this beat and the part under the pointer, if any.
        clip: Option<(&'a Clip, ClipPart)>,
    },
}

/// Vertical geometry shared by the ruler, track headers and lanes.
#[derive(Clone, Copy, Debug)]
pub struct Rows {
    pub(super) ruler: f32,
    pub(super) track: f32,
    pub(super) strip: f32,
}

impl Rows {
    /// Set the heights of the ruler and all track rows, in points.
    pub const fn new(ruler: f32, track: f32) -> Self {
        let third = track / 3.0;
        let strip = if third < ruler { third } else { ruler };
        Self {
            ruler,
            track,
            strip,
        }
    }

    /// Override the clip title-strip height used for both painting and hit testing.
    #[must_use]
    pub const fn with_strip(mut self, strip: f32) -> Self {
        self.strip = strip;
        self
    }

    pub(crate) fn unscaled(self) -> Self {
        Self::new(self.ruler, self.ruler).with_strip(self.strip)
    }

    pub(super) fn strip_bottom(self, block: Rect) -> f32 {
        (block.top() + self.strip).min(block.bottom())
    }

    pub(crate) fn ruler(self, pane: Rect) -> Rect {
        pane.with_max_y(pane.top() + self.ruler)
    }

    pub(crate) fn lane(self, pane: Rect, index: usize) -> Rect {
        Rect::from_min_size(
            pos2(
                pane.left(),
                self.ruler(pane).bottom() + self.track * index as f32,
            ),
            vec2(pane.width(), self.track),
        )
    }

    pub(super) fn clip_block(self, pane: Rect, index: usize) -> Rect {
        self.lane(pane, index)
            .intersect(pane)
            .shrink2(vec2(0.0, 1.0))
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the nonnegative viewport holds only whole lanes"
    )]
    pub(crate) fn count(self, height: f32) -> usize {
        if self.track <= 0.0 {
            return 0;
        }
        ((height - self.ruler).max(0.0) / self.track) as usize
    }
}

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

    pub(super) const fn set_cell_width(&mut self, cell_width: f32) {
        self.cell_width = cell_width;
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

    /// Return the start beat of a one-based bar.
    pub fn beat_of_bar(bar: u64) -> f64 {
        bar.saturating_sub(1) as f64 * Ticks::BAR.beats()
    }

    /// Choose the smallest power-of-two stride that fits the padded label width.
    pub fn label_stride(&self, label_width: f32) -> u32 {
        let bar_width = self.points_per_beat() * Ticks::BAR.beats();
        let mut stride = 1_u32;
        while let Some(next) = stride.checked_mul(2) {
            if bar_width * f64::from(stride) >= f64::from(label_width) {
                break;
            }
            stride = next;
        }
        stride
    }

    /// Zoom around a local x coordinate, without scrolling before the song start.
    pub fn zoom(&mut self, x: f32, factor: f64) {
        let anchor = self.beat_at(x);
        self.cells_per_beat = (self.cells_per_beat * factor).clamp(0.25, 8.0);
        self.first_beat = (anchor - f64::from(x) / self.points_per_beat()).max(0.0);
    }

    pub(super) fn scroll(&mut self, points: f64) {
        self.first_beat = (self.first_beat + points / self.points_per_beat()).max(0.0);
    }

    /// Scroll just enough to reveal a bar, favoring its start if it cannot fit.
    pub fn show_bar(&mut self, bar: u64, width: f32) {
        let start = Self::beat_of_bar(bar);
        let end = start + Ticks::BAR.beats();
        let visible = f64::from(width) / self.points_per_beat();
        self.first_beat = self
            .first_beat
            .clamp((end - visible).clamp(0.0, start), start);
    }

    pub(super) fn show_beat(&mut self, beat: f64, width: f32) {
        // Leave room for the point square beside the cursor, except at song start.
        let inset = f64::from(4.0_f32.min(width / 2.0));
        let left = (beat - (f64::from(width) - inset) / self.points_per_beat()).max(0.0);
        let right = (beat - inset / self.points_per_beat()).max(0.0);
        self.first_beat = self.first_beat.clamp(left, right);
    }

    /// Hit test the ruler and visible tracks in pane coordinates.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pane containment bounds the nonnegative row coordinate"
    )]
    pub fn hit_test(
        self,
        pane: Rect,
        rows: Rows,
        tracks: &[Arc<Track>],
        point: Pos2,
    ) -> Option<Hit<'_>> {
        if !pane.is_positive() || !pane.contains(point) {
            return None;
        }
        let x = point.x - pane.left();
        let beat = self.beat_at(x);
        let y = point.y - rows.ruler(pane).bottom();
        if y < 0.0 {
            return Some(Hit::Ruler {
                bar: Self::bar_of(beat),
            });
        }
        if rows.track <= 0.0 {
            return None;
        }
        let index = (y / rows.track) as usize;
        let track = tracks.get(index)?;
        let clip = clip_at(track, beat).map(|clip| {
            let left = self.x_of(clip.start().beats());
            let right = self.x_of(clip.end().beats());
            let audio = clip.audio().is_some();
            let edge = if audio {
                6.0_f32.min((right - left) / 3.0)
            } else {
                self.cell_width / 2.0
            };
            let block = rows.clip_block(pane, index);
            let handle = self
                .fade_handles(clip, block)
                .find(|(_, rect)| rect.contains(point));
            let part = if let Some((side, _)) = handle {
                ClipPart::Fade(side)
            } else if audio && left >= 0.0 && x - left <= edge {
                ClipPart::LeftEdge
            } else if right - x <= edge {
                ClipPart::RightEdge
            } else if point.y < rows.strip_bottom(block) {
                ClipPart::TitleStrip
            } else {
                ClipPart::Body
            };
            (clip, part)
        });
        Some(Hit::Lane { index, beat, clip })
    }

    pub(super) fn fade_handles(
        self,
        clip: &Clip,
        block: Rect,
    ) -> impl Iterator<Item = (FadeSide, Rect)> {
        let left = block.left() + self.x_of(clip.start().beats());
        let right = block.left() + self.x_of(clip.end().beats());
        let visible = clip.audio().is_some() && right - left >= 24.0;
        [(FadeSide::In, left + 1.0), (FadeSide::Out, right - 7.0)]
            .into_iter()
            .map(move |(side, x)| {
                (
                    side,
                    Rect::from_min_size(pos2(x, block.top() + 1.0), vec2(6.0, 6.0)),
                )
            })
            .filter(move |(_, rect)| visible && block.contains_rect(*rect))
    }

    /// Yield the visible part of each pass in the given lane and mark the first pass.
    pub fn clip_rects(self, clip: &Clip, lane: Rect) -> impl Iterator<Item = (Rect, bool)> {
        self.clip_passes(clip, lane)
            .map(|(rect, _, pass)| (rect, pass == 0))
    }

    pub(super) fn clip_passes(
        self,
        clip: &Clip,
        lane: Rect,
    ) -> impl Iterator<Item = (Rect, f64, u32)> {
        let beat = move |pass| clip.pass_boundary(pass).beats();
        (0..clip.loops())
            .map_while(move |pass| {
                let start = beat(pass);
                let left = lane.left() + self.x_of(start);
                (left < lane.right()).then(|| {
                    let right = lane.left() + self.x_of(beat(pass + 1));
                    let rect = Rect::from_min_max(
                        pos2(left.max(lane.left()), lane.top()),
                        pos2(right.min(lane.right()), lane.bottom()),
                    );
                    (rect, start, pass)
                })
            })
            .filter(|(rect, _, _)| rect.is_positive())
    }
}

pub(super) fn clip_at(track: &Track, beat: f64) -> Option<&Clip> {
    let clips = track.clips();
    let index = clips.partition_point(|clip| clip.end().beats() <= beat);
    clips.get(index).filter(|clip| clip.start().beats() <= beat)
}
