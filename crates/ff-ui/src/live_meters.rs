//! Falling peak marks and stopped meter repaint timing.

use std::time::Duration;

use egui::{Painter, Rect};
use ff_dsp::{METER_FLOOR_DBFS, METER_SLOTS, MeterFrame, MeterKey};

use crate::{Palette, mixer_view::StereoMeter};

const FLOOR: [f32; 2] = [METER_FLOOR_DBFS; 2];
const DECAY_DB_PER_SECOND: f64 = 40.0;
pub(crate) const REPAINT_INTERVAL: Duration = Duration::from_millis(33);

/// Bounded peak history for views of the same sampled meter frame.
#[derive(Debug)]
pub struct LiveMeters {
    strips: [Option<(MeterKey, [f32; 2])>; METER_SLOTS],
    master: [f32; 2],
    last_time: Option<f64>,
}

impl Default for LiveMeters {
    fn default() -> Self {
        Self {
            strips: [None; METER_SLOTS],
            master: FLOOR,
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
        self.master = falling(self.master, frame.level("master"), decay);
        let mut active = visible(self.master) || frame.visible_reduction().is_some();
        let mut strips = [None; METER_SLOTS];
        for (index, (key, levels)) in frame.strips().enumerate() {
            // Look up moved strips in the previous frame; never give a new strip
            // the peak mark left behind by the old occupant of its position.
            let previous = self.strips[index]
                .filter(|(old, _)| *old == key)
                .map_or_else(|| self.strip_peak(key), |(_, peak)| peak);
            let peak = falling(previous, levels, decay);
            active |= visible(peak);
            strips[index] = Some((key, peak));
        }
        self.strips = strips;
        active.then_some(REPAINT_INTERVAL)
    }

    /// Peak marks in dBFS for a track, return, or `master`. Hidden marks are at the floor.
    pub fn peak_dbfs(&self, id: &str) -> [f32; 2] {
        if id == "master" {
            self.master
        } else {
            MeterKey::from_id(id).map_or(FLOOR, |key| self.strip_peak(key))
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

    fn strip_peak(&self, key: MeterKey) -> [f32; 2] {
        self.strips
            .iter()
            .map_while(|slot| *slot)
            .find(|(old, _)| *old == key)
            .map_or(FLOOR, |(_, peak)| peak)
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

    pub(crate) fn visible_reduction(self) -> Option<f32> {
        self.frame.visible_reduction()
    }
}

pub(crate) fn dbfs(peak: f32) -> f32 {
    20.0 * peak.log10()
}

fn falling(previous: [f32; 2], levels: [f32; 2], decay: f32) -> [f32; 2] {
    std::array::from_fn(|channel| {
        (previous[channel] - decay)
            .max(dbfs(levels[channel]))
            .max(METER_FLOOR_DBFS)
    })
}

fn visible(peak: [f32; 2]) -> bool {
    peak.into_iter().any(|db| db > METER_FLOOR_DBFS)
}
