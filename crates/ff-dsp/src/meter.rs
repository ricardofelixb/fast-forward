use std::{
    hint::spin_loop,
    mem,
    sync::atomic::{
        AtomicBool, AtomicU32, AtomicU64,
        Ordering::{Acquire, Relaxed, Release},
        fence,
    },
};

use crate::effects::Stereo;

/// Maximum number of metered tracks and returns combined.
pub const METER_SLOTS: usize = 256;
/// The bottom of the displayed peak meter, in dBFS.
pub const METER_FLOOR_DBFS: f32 = -60.0;
const METER_FLOOR: f32 = 0.001; // Linear amplitude at -60 dBFS.
const RETURN_BIT: u32 = 0x8000_0000;

/// The current linear sample peaks for a stereo strip.
#[derive(Debug)]
pub struct StripLevel {
    /// Project strip ID, or `master`.
    pub id: String,
    /// Left channel peak.
    pub left: f32,
    /// Right channel peak.
    pub right: f32,
}

/// A snapshot of the live meter bank.
#[derive(Debug)]
pub struct MeterReading {
    /// Track and return peaks in mixer order.
    pub strips: Vec<StripLevel>,
    /// Master peaks after limiting and before the click.
    pub master: StripLevel,
    /// Current limiter attenuation, in nonpositive dB.
    pub reduction_db: f32,
}

impl MeterReading {
    /// Gain reduction large enough to show on the limiter meter.
    pub fn visible_reduction(&self) -> Option<f32> {
        limiter_reducing(self.reduction_db).then_some(self.reduction_db)
    }

    /// Whether any meter is above its display floor.
    pub fn active(&self) -> bool {
        self.visible_reduction().is_some()
            || std::iter::once(&self.master)
                .chain(&self.strips)
                .any(|level| above_floor([level.left, level.right]))
    }
}

// Below a tenth of a dB the reduction is not displayed. The limiter's
// asymptotic release can stay infinitesimally below unity on silent input.
fn limiter_reducing(db: f32) -> bool {
    db < -0.1
}

fn above_floor([left, right]: Stereo) -> bool {
    left > METER_FLOOR || right > METER_FLOOR
}

/// Stereo sample peaks published by a single audio callback and read by any thread.
#[derive(Debug)]
pub struct MeterBank {
    strips: [Slot; METER_SLOTS],
    master: [AtomicU32; 2],
    reduction: AtomicU32,
    sequence: AtomicU64,
    active: AtomicBool,
}

#[derive(Debug, Default)]
struct Slot {
    key: AtomicU32,
    levels: [AtomicU32; 2],
}

impl Default for MeterBank {
    fn default() -> Self {
        Self {
            strips: std::array::from_fn(|_| Slot::default()),
            master: Default::default(),
            reduction: AtomicU32::default(),
            sequence: AtomicU64::default(),
            active: AtomicBool::default(),
        }
    }
}

impl MeterBank {
    /// Whether the most recent buffer had visible meter activity, without reading the strips.
    pub fn active(&self) -> bool {
        self.active.load(Acquire)
    }

    /// Reads the latest peaks. Only the reader allocates.
    pub fn read(&self) -> MeterReading {
        let (strips, master, reduction_db) = loop {
            let sequence = self.sequence.load(Acquire);
            if sequence.is_multiple_of(2) {
                let mut strips = [(0, [0.0; 2]); METER_SLOTS];
                for (raw, slot) in strips.iter_mut().zip(&self.strips) {
                    *raw = (slot.key.load(Relaxed), load(&slot.levels));
                }
                let master = load(&self.master);
                let reduction_db = f32::from_bits(self.reduction.load(Relaxed));
                // If any read saw the next write, its opening fence makes the odd
                // sequence visible here. Retry rather than pair a key with stale levels.
                fence(Acquire);
                if self.sequence.load(Relaxed) == sequence {
                    break (strips, master, reduction_db);
                }
            }
            spin_loop();
        };
        MeterReading {
            strips: strips
                .into_iter()
                .filter(|(key, _)| *key != 0)
                .map(|(key, levels)| {
                    let kind = if key & RETURN_BIT == 0 { 't' } else { 'r' };
                    level(format!("{kind}{}", key & !RETURN_BIT), levels)
                })
                .collect(),
            master: level("master".into(), master),
            reduction_db,
        }
    }

    pub(crate) fn publish<'a>(
        &self,
        peaks: impl Iterator<Item = &'a mut Peak>,
        master: Stereo,
        reduction: f32,
        decay: f32,
    ) {
        let sequence = self.sequence.load(Relaxed);
        self.sequence.store(sequence.wrapping_add(1), Relaxed);
        fence(Release);
        let mut active = above_floor(master) || limiter_reducing(reduction);
        let mut slots = self.strips.iter();
        for peak in peaks {
            let levels = peak.finish(decay);
            if let Some(slot) = slots.next() {
                store(&slot.levels, levels);
                slot.key.store(peak.key, Relaxed);
                active |= peak.key != 0 && above_floor(levels);
            }
        }
        for slot in slots {
            slot.key.store(0, Relaxed);
        }
        store(&self.master, master);
        self.reduction.store(reduction.to_bits(), Relaxed);
        self.sequence.store(sequence.wrapping_add(2), Release);
        self.active.store(active, Release);
    }
}

fn load(levels: &[AtomicU32; 2]) -> Stereo {
    levels
        .each_ref()
        .map(|level| f32::from_bits(level.load(Relaxed)))
}

fn store(levels: &[AtomicU32; 2], peaks: Stereo) {
    for (level, peak) in levels.iter().zip(peaks) {
        level.store(peak.to_bits(), Relaxed);
    }
}

fn level(id: String, [left, right]: Stereo) -> StripLevel {
    StripLevel { id, left, right }
}

#[derive(Debug, Default)]
pub(crate) struct Peak {
    key: u32,
    current: Stereo,
    previous: Stereo,
}

impl Peak {
    pub(crate) fn new(id: &str, kind: char) -> Self {
        let key = id
            .strip_prefix(kind)
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|&n| (1..RETURN_BIT).contains(&n))
            .map_or(0, |n| if kind == 'r' { n | RETURN_BIT } else { n });
        Self {
            key,
            ..Self::default()
        }
    }

    pub(crate) fn add(&mut self, [left, right]: Stereo) {
        self.current[0] = self.current[0].max(left.abs());
        self.current[1] = self.current[1].max(right.abs());
    }

    pub(crate) fn finish(&mut self, decay: f32) -> Stereo {
        for (previous, peak) in self.previous.iter_mut().zip(mem::take(&mut self.current)) {
            let level = peak.max(*previous * decay);
            *previous = if level < 1e-6 { 0.0 } else { level };
        }
        self.previous
    }
}

#[cfg(test)]
mod tests {
    use super::{METER_FLOOR, MeterBank, Peak};

    #[test]
    fn visible_meter_activity_ends_at_the_display_floor() {
        let bank = MeterBank::default();
        let mut peak = Peak::new("r1", 'r');
        for (right, master, reduction, active) in [
            (0.0, [0.0; 2], 0.0, false),
            (2.0 * METER_FLOOR, [0.0; 2], 0.0, true),
            (METER_FLOOR, [0.0; 2], 0.0, false),
            (0.0, [0.01, 0.0], 0.0, true),
            (0.0, [0.0; 2], -0.2, true),
            (0.0, [0.0; 2], -0.01, false),
        ] {
            peak.add([0.0, right]);
            bank.publish(std::iter::once(&mut peak), master, reduction, 0.0);
            assert_eq!(bank.active(), active);
            assert_eq!(bank.read().active(), active);
        }
    }
}
