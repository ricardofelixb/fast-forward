//! Falling peak marks, latched peak history, and stopped meter repaint timing.

use std::time::Duration;

use egui::{Painter, Rect};
use ff_core::Project;
use ff_dsp::{METER_FLOOR_DBFS, METER_SLOTS, MeterFrame, MeterKey};

use crate::{Palette, mixer_view::StereoMeter};

const FLOOR: [f32; 2] = [METER_FLOOR_DBFS; 2];
const DECAY_DB_PER_SECOND: f64 = 40.0;
pub(crate) const REPAINT_INTERVAL: Duration = Duration::from_millis(33);

/// Bounded peak history for views of the same sampled meter frame.
#[derive(Debug)]
pub struct LiveMeters {
    strips: [Option<(MeterKey, Peaks)>; METER_SLOTS],
    master: Peaks,
    last_time: Option<f64>,
}

impl Default for LiveMeters {
    fn default() -> Self {
        Self {
            strips: [None; METER_SLOTS],
            master: Peaks::default(),
            last_time: None,
        }
    }
}

impl LiveMeters {
    /// Updates the marks using egui frame time in seconds and returns the stopped repaint delay.
    pub fn update(&mut self, frame: &MeterFrame, time: f64) -> Option<Duration> {
        let elapsed = self.last_time.replace(time).map_or(0.0, |last| time - last);
        #[expect(clippy::cast_possible_truncation, reason = "meter levels use f32")]
        let decay = (elapsed.max(0.0) * DECAY_DB_PER_SECOND) as f32;
        self.master.update(frame.level("master"), decay);
        let mut active = visible(self.master.falling) || frame.visible_reduction().is_some();
        let mut strips = [None; METER_SLOTS];
        for (index, (key, levels)) in frame.strips().enumerate() {
            // Look up moved strips in the previous frame; never give a new strip
            // the peak mark left behind by the old occupant of its position.
            let mut peaks = self.strips[index]
                .filter(|(old, _)| *old == key)
                .map_or_else(|| self.strip_peaks(key), |(_, peaks)| peaks);
            peaks.update(levels, decay);
            active |= visible(peaks.falling);
            strips[index] = Some((key, peaks));
        }
        self.strips = strips;
        active.then_some(REPAINT_INTERVAL)
    }

    /// Peak marks in dBFS for a track, return, or `master`. Hidden marks are at the floor.
    pub fn peak_dbfs(&self, id: &str) -> [f32; 2] {
        self.peaks(id).falling
    }

    pub(crate) fn clear_hold(&mut self, id: &str, frame: &MeterFrame) {
        if id == "master" {
            self.master.clear(frame.level(id));
        } else if let Some(key) = MeterKey::from_id(id)
            && let Some((_, peaks)) = self
                .strips
                .iter_mut()
                .flatten()
                .find(|(old, _)| *old == key)
        {
            peaks.clear(frame.level(id));
        }
    }

    pub(crate) fn rekey_tracks(&mut self, previous: &Project, current: &Project) {
        for slot in &mut self.strips {
            if let Some((key, history)) = *slot
                && let Some(track) = previous
                    .tracks()
                    .iter()
                    .find(|track| MeterKey::from_id(track.id()) == Some(key))
            {
                // A moved track keeps its own history, not the history of whoever had its new ID.
                *slot = current
                    .track_by_key(track.key())
                    .and_then(|track| MeterKey::from_id(track.id()))
                    .map(|key| (key, history));
            }
        }
    }

    /// Paints a track's stereo fills and falling peaks in its header slot.
    pub fn draw_header(
        &self,
        painter: &Painter,
        slot: Rect,
        frame: &MeterFrame,
        id: &str,
        palette: &Palette,
    ) {
        if slot.width() <= 4.0 || slot.height() < 3.0 {
            return;
        }
        // Separate the wells from the row even when the row uses the same selection color.
        painter.rect_filled(slot, 0, palette.background);
        self.view(frame)
            .stereo(id)
            .paint(painter, slot, true, palette);
    }

    pub(crate) fn view<'a>(&'a self, frame: &'a MeterFrame) -> MeterView<'a> {
        MeterView {
            frame,
            peaks: Some(self),
        }
    }

    fn peaks(&self, id: &str) -> Peaks {
        if id == "master" {
            self.master
        } else {
            MeterKey::from_id(id).map_or_else(Peaks::default, |key| self.strip_peaks(key))
        }
    }

    fn strip_peaks(&self, key: MeterKey) -> Peaks {
        self.strips
            .iter()
            .flatten()
            .find(|(old, _)| *old == key)
            .map_or_else(Peaks::default, |(_, peaks)| *peaks)
    }
}

#[derive(Debug, Clone, Copy)]
struct Peaks {
    falling: [f32; 2],
    held: f32,
    cleared: Option<[u32; 2]>,
}

impl Default for Peaks {
    fn default() -> Self {
        Self {
            falling: FLOOR,
            held: METER_FLOOR_DBFS,
            cleared: None,
        }
    }
}

impl Peaks {
    fn update(&mut self, sample: [f32; 2], decay: f32) {
        let levels = sample.map(dbfs);
        for (mark, db) in self.falling.iter_mut().zip(levels) {
            *mark = (*mark - decay).max(db).max(METER_FLOOR_DBFS);
        }
        if self.cleared != Some(sample.map(f32::to_bits)) {
            self.cleared = None;
            self.held = self.held.max(levels[0]).max(levels[1]);
        }
    }

    fn clear(&mut self, sample: [f32; 2]) {
        self.held = METER_FLOOR_DBFS;
        // Reading the same snapshot on the next UI frame must not immediately undo the click.
        self.cleared = Some(sample.map(f32::to_bits));
    }
}

/// The same live readings and peak history for every meter in a frame.
#[derive(Clone, Copy)]
pub(crate) struct MeterView<'a> {
    frame: &'a MeterFrame,
    peaks: Option<&'a LiveMeters>,
}

impl<'a> MeterView<'a> {
    pub(crate) fn from_frame(frame: &'a MeterFrame) -> Self {
        Self { frame, peaks: None }
    }

    pub(crate) fn stereo(self, id: &str) -> StereoMeter {
        StereoMeter::new(
            self.frame.level(id),
            self.peaks.map(|peaks| peaks.peak_dbfs(id)),
        )
    }

    pub(crate) fn held_peak(self, id: &str) -> f32 {
        self.peaks.map_or_else(
            || {
                let [left, right] = self.frame.level(id).map(dbfs);
                left.max(right)
            },
            |peaks| peaks.peaks(id).held,
        )
    }

    pub(crate) fn visible_reduction(self) -> Option<f32> {
        self.frame.visible_reduction()
    }
}

pub(crate) fn dbfs(peak: f32) -> f32 {
    20.0 * peak.log10()
}

pub(crate) fn paint_reduction(
    painter: &Painter,
    rect: Rect,
    reading: Option<f32>,
    palette: &Palette,
) {
    painter.rect_filled(rect, 0, palette.selection);
    if let Some(db) = reading {
        let height = rect.height() * (-db / 24.0).clamp(0.0, 1.0);
        painter.rect_filled(rect.with_max_y(rect.top() + height), 0, palette.yellow);
    }
}

fn visible(peak: [f32; 2]) -> bool {
    peak.into_iter().any(|db| db > METER_FLOOR_DBFS)
}
