//! Geometry shared by drawing and input. Coordinates are relative to the grid.

use std::ops::Range;

use egui::{Pos2, Rect, pos2};
use ff_core::{Clip, Note, Ticks};

const DIVISIONS: [u8; 7] = [16, 8, 6, 4, 3, 2, 1];

/// Song beats inside the first pass of a clip.
pub(super) fn window(clip: &Clip) -> Range<f64> {
    let start = clip.start().beats();
    start..start + clip.length().beats()
}

/// Beats where the roll cursor can place a note for this clip or empty bar.
pub fn cursor_range(clip: Option<&Clip>, bar: f64, next_start: Option<f64>) -> Range<f64> {
    let (start, end) = match clip {
        Some(clip) if clip.span() != clip.length() => return window(clip),
        Some(clip) => (
            clip.start().beats(),
            clip.end().beats() + Ticks::BAR.beats(),
        ),
        None => (bar, bar + Ticks::BAR.beats()),
    };
    start..next_start.map_or(end, |next| end.min(next))
}

/// Draw a playhead inside a repeat at its matching beat in the first pass.
pub fn playhead(clip: &Clip, position: f64) -> f64 {
    let first = window(clip);
    if (first.end..clip.end().beats()).contains(&position) {
        first.start + (position - first.start) % clip.length().beats()
    } else {
        position
    }
}

/// A hit in drawing order, with a separate resize zone on the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Index in the supplied notes.
    pub index: usize,
    /// Whether the pointer is within six points of the right edge.
    pub edge: bool,
}

/// A viewport over the pitch and time grid.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Horizontal scale.
    pub beats_per_px: f64,
    /// Beat at the left edge.
    pub first_beat: f64,
    /// Height of a pitch row.
    pub row_height: f32,
    /// MIDI pitch of the top row.
    pub top_pitch: u8,
    grid: usize,
}

impl Default for View {
    fn default() -> Self {
        Self {
            beats_per_px: 1.0 / 80.0,
            first_beat: 0.0,
            row_height: 18.0,
            top_pitch: 60,
            grid: 3,
        }
    }
}

impl View {
    /// Map a local x coordinate to a beat.
    pub fn beat_at(self, x: f32) -> f64 {
        self.first_beat + f64::from(x) * self.beats_per_px
    }

    /// Map a beat to a local x coordinate, even outside the viewport.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "egui positions are single precision"
    )]
    pub fn x_of(self, beat: f64) -> f32 {
        ((beat - self.first_beat) / self.beats_per_px) as f32
    }

    /// Map a local y coordinate to the nearest valid pitch row.
    pub fn pitch_at(self, y: f32) -> u8 {
        midi(i16::from(self.top_pitch).saturating_sub(self.row_offset(y)))
    }

    /// Return the top edge of a pitch row.
    pub fn y_of(self, pitch: u8) -> f32 {
        (f32::from(self.top_pitch) - f32::from(pitch)) * self.row_height
    }

    /// Return the active grid step in beats.
    pub fn step(self) -> f64 {
        1.0 / f64::from(self.divisions())
    }

    pub(super) fn divisions(self) -> u8 {
        DIVISIONS[self.grid]
    }

    /// Choose a finer or coarser grid step.
    pub fn change_grid(&mut self, delta: isize) {
        self.grid = self
            .grid
            .saturating_add_signed(delta)
            .min(DIVISIONS.len() - 1);
    }

    /// Round to the nearest grid point unless snapping is disabled.
    pub fn snap(self, beat: f64, enabled: bool) -> f64 {
        if enabled {
            (beat / self.step()).round() * self.step()
        } else {
            beat
        }
    }

    /// Locate the containing cell rather than the nearest grid line.
    pub(super) fn cell_start(self, beat: f64, snap: bool) -> f64 {
        if snap {
            let divisions = f64::from(self.divisions());
            (beat * divisions).floor() / divisions
        } else {
            beat
        }
    }

    /// Return the note's rectangle in grid coordinates.
    pub fn note_rect(self, note: &Note) -> Rect {
        self.rect(
            note.start().beats(),
            note.length().beats(),
            note.pitch().midi(),
        )
    }

    pub(super) fn rect(self, start: f64, length: f64, pitch: u8) -> Rect {
        let y = self.y_of(pitch);
        Rect::from_min_max(
            pos2(self.x_of(start), y),
            pos2(self.x_of(start + length), y + self.row_height),
        )
    }

    /// Find the last-drawn note at a point and its resize zone.
    pub fn hit(self, pos: Pos2, notes: &[Note]) -> Option<Hit> {
        notes.iter().enumerate().rev().find_map(|(index, note)| {
            let rect = self.note_rect(note);
            (rect.contains(pos) && pos.y < rect.max.y).then_some(Hit {
                index,
                edge: rect.max.x - pos.x <= 6.0,
            })
        })
    }

    /// Zoom around a local x coordinate, stopping at the beginning of time.
    pub fn zoom(&mut self, x: f32, factor: f64) {
        let anchor = self.beat_at(x);
        self.beats_per_px = (self.beats_per_px * factor).clamp(1.0 / 1024.0, 0.25);
        self.first_beat = (anchor - f64::from(x) * self.beats_per_px).max(0.0);
    }

    /// Pan by beats and semitones without leaving the timeline or MIDI range.
    pub fn scroll(&mut self, beats: f64, pitches: i16) {
        self.first_beat = (self.first_beat + beats).max(0.0);
        self.top_pitch = midi(i16::from(self.top_pitch).saturating_add(pitches));
    }

    /// Centre the pitch range in the viewport, returning its middle pitch.
    pub fn center(&mut self, notes: &[Note], height: f32) -> u8 {
        let center = notes
            .iter()
            .map(|note| note.pitch().midi())
            .min()
            .zip(notes.iter().map(|note| note.pitch().midi()).max())
            .map_or(60, |(low, high)| u8::midpoint(low, high));
        self.top_pitch = center;
        self.scroll(0.0, self.row_offset(height / 2.0));
        center
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "integer row offset saturates before MIDI clamping"
    )]
    pub(super) fn row_offset(self, y: f32) -> i16 {
        (y / self.row_height).floor() as i16
    }
}

pub(super) fn midi(pitch: i16) -> u8 {
    u8::try_from(pitch.clamp(0, 127)).expect("clamped to the MIDI range")
}
