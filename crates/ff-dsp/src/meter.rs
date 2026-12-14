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
/// Maximum number of metered per-stage insert and bus effect slots combined.
pub const METER_STAGE_SLOTS: usize = 1024;
/// The bottom of the displayed peak meter, in dBFS.
pub const METER_FLOOR_DBFS: f32 = -60.0;
const METER_FLOOR: f32 = 0.001; // Linear amplitude at -60 dBFS.
const RETURN_BIT: u32 = 0x8000_0000;
pub(crate) const MASTER_KEY: u32 = RETURN_BIT;
const STAGE_ID_BYTES: usize = 32;

/// Current post-stage linear sample peaks and optional compressor gain reduction.
#[derive(Clone, Debug, PartialEq)]
pub struct StageLevel {
    /// Insert or bus effect ID within its owning strip.
    pub id: String,
    /// Left channel post-stage peak.
    pub left: f32,
    /// Right channel post-stage peak.
    pub right: f32,
    /// Built-in compressor gain reduction in nonpositive dB (before makeup), if any.
    pub reduction_db: Option<f32>,
}

/// Allocation-free post-stage peak and optional compressor reduction from a [`MeterFrame`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StageReading {
    /// Left and right linear post-stage peaks.
    pub peaks: Stereo,
    /// Built-in compressor gain reduction in nonpositive dB (before makeup), if any.
    pub reduction_db: Option<f32>,
}

impl StageReading {
    /// Gain reduction large enough to show on a compressor meter.
    pub fn visible_reduction(self) -> Option<f32> {
        self.reduction_db.filter(|&db| limiter_reducing(db))
    }
}

/// The current linear sample peaks for a stereo strip.
#[derive(Debug)]
pub struct StripLevel {
    /// Project strip ID, or `master`.
    pub id: String,
    /// Left channel peak.
    pub left: f32,
    /// Right channel peak.
    pub right: f32,
    /// Stereo peaks entering the strip's effect chain, before the first stage.
    pub chain_input: Stereo,
    /// Post-stage peaks and optional compressor reduction, in signal order.
    pub stages: Vec<StageLevel>,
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
                .any(|level| {
                    above_floor([level.left, level.right])
                        || above_floor(level.chain_input)
                        || level.stages.iter().any(|stage| {
                            above_floor([stage.left, stage.right])
                                || stage.reduction_db.is_some_and(limiter_reducing)
                        })
                })
    }
}

/// A compact track or return ID from the meter bank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeterKey(u32);

impl MeterKey {
    /// Encodes an existing track or return ID for meter lookup.
    pub fn from_id(id: &str) -> Option<Self> {
        let kind = match id.as_bytes().first()? {
            b't' => 't',
            b'r' => 'r',
            _ => return None,
        };
        Self::with_kind(id, kind)
    }

    pub(crate) const fn raw(self) -> u32 {
        self.0
    }

    pub(crate) fn with_kind(id: &str, kind: char) -> Option<Self> {
        let n = id.strip_prefix(kind)?.parse::<u32>().ok()?;
        (1..RETURN_BIT)
            .contains(&n)
            .then_some(Self(if kind == 'r' { n | RETURN_BIT } else { n }))
    }

    fn id(self) -> String {
        let kind = if self.0 & RETURN_BIT == 0 { 't' } else { 'r' };
        format!("{kind}{}", self.0 & !RETURN_BIT)
    }
}

fn owner_key(id: &str) -> Option<u32> {
    if id == "master" {
        Some(MASTER_KEY)
    } else {
        MeterKey::from_id(id).map(|key| key.0)
    }
}

/// Compact fixed-width ASCII effect or insert ID (up to 32 bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StageId {
    bytes: [u8; STAGE_ID_BYTES],
    len: u8,
}

impl StageId {
    pub(crate) fn from_id(id: &str) -> Self {
        let mut bytes = [0_u8; STAGE_ID_BYTES];
        let mut len = 0;
        for ch in id.chars() {
            let mut buf = [0_u8; 4];
            let encoded = ch.encode_utf8(&mut buf).as_bytes();
            if encoded.contains(&0) || len + encoded.len() > STAGE_ID_BYTES {
                break;
            }
            bytes[len..len + encoded.len()].copy_from_slice(encoded);
            len += encoded.len();
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "len is bounded by STAGE_ID_BYTES (32)"
        )]
        Self {
            bytes,
            len: len as u8,
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    fn to_words(self) -> [u64; 4] {
        std::array::from_fn(|index| {
            let offset = index * 8;
            let mut chunk = [0_u8; 8];
            chunk.copy_from_slice(&self.bytes[offset..offset + 8]);
            u64::from_ne_bytes(chunk)
        })
    }

    fn from_words(words: [u64; 4]) -> Self {
        let mut bytes = [0_u8; STAGE_ID_BYTES];
        for (chunk, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *chunk = word.to_ne_bytes();
        }
        let len = bytes.iter().position(|&b| b == 0).unwrap_or(STAGE_ID_BYTES);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "len is bounded by STAGE_ID_BYTES (32)"
        )]
        Self {
            bytes,
            len: len as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StageEntry {
    owner: u32,
    id: StageId,
    levels: Stereo,
    reduction_db: Option<f32>,
}

impl StageEntry {
    fn reading(self) -> StageReading {
        StageReading {
            peaks: self.levels,
            reduction_db: self.reduction_db,
        }
    }
}

/// Reusable, allocation-free snapshot of the live meter bank.
#[derive(Debug)]
pub struct MeterFrame {
    strips: [(MeterKey, Stereo); METER_SLOTS],
    chain_inputs: [Stereo; METER_SLOTS],
    master: Stereo,
    master_chain_input: Stereo,
    reduction_db: f32,
    stages: Box<[StageEntry]>,
    stage_count: usize,
}

impl Default for MeterFrame {
    fn default() -> Self {
        Self {
            strips: [(MeterKey::default(), [0.0; 2]); METER_SLOTS],
            chain_inputs: [[0.0; 2]; METER_SLOTS],
            master: [0.0; 2],
            master_chain_input: [0.0; 2],
            reduction_db: 0.0,
            stages: vec![StageEntry::default(); METER_STAGE_SLOTS].into_boxed_slice(),
            stage_count: 0,
        }
    }
}

impl MeterFrame {
    /// Replaces the frame with caller-supplied linear peaks, in strip order up to the bank limit.
    /// Clears chain-input and per-stage readings.
    pub fn set_levels<'a>(
        &mut self,
        strips: impl IntoIterator<Item = (&'a str, Stereo)>,
        master: Stereo,
        reduction_db: f32,
    ) {
        let mut strips = strips.into_iter();
        for (slot, chain_input) in self.strips.iter_mut().zip(&mut self.chain_inputs) {
            *slot = strips
                .next()
                .and_then(|(id, peaks)| Some((MeterKey::from_id(id)?, peaks)))
                .unwrap_or_default();
            *chain_input = [0.0; 2];
        }
        self.master = master;
        self.master_chain_input = [0.0; 2];
        self.reduction_db = reduction_db;
        self.stage_count = 0;
    }

    /// Replaces chain-input and per-stage readings on the frame, capped at [`METER_STAGE_SLOTS`].
    pub fn set_stages<'a>(
        &mut self,
        chain_inputs: impl IntoIterator<Item = (&'a str, Stereo)>,
        stages: impl IntoIterator<Item = (&'a str, &'a str, Stereo, Option<f32>)>,
    ) {
        self.chain_inputs.fill([0.0; 2]);
        self.master_chain_input = [0.0; 2];
        for (id, peaks) in chain_inputs {
            if id == "master" {
                self.master_chain_input = peaks;
            } else if let Some(key) = MeterKey::from_id(id)
                && let Some(index) = self.strips.iter().position(|(slot, _)| *slot == key)
            {
                self.chain_inputs[index] = peaks;
            }
        }
        let mut count = 0;
        for (strip_id, effect_id, levels, reduction_db) in stages {
            if count >= METER_STAGE_SLOTS {
                break;
            }
            let Some(owner) = owner_key(strip_id) else {
                continue;
            };
            self.stages[count] = StageEntry {
                owner,
                id: StageId::from_id(effect_id),
                levels,
                reduction_db: reduction_db.map(normalize_reduction),
            };
            count += 1;
        }
        self.stage_count = count;
    }

    /// Track and return peaks in bank order, skipping empty slots.
    pub fn strips(&self) -> impl Iterator<Item = (MeterKey, Stereo)> + '_ {
        self.strips.iter().copied().filter(|(key, _)| key.0 != 0)
    }

    /// Linear stereo peaks for a track, return, or `master`. Missing IDs read as silence.
    pub fn level(&self, id: &str) -> Stereo {
        if id == "master" {
            return self.master;
        }
        MeterKey::from_id(id)
            .and_then(|key| self.strips().find(|(candidate, _)| *candidate == key))
            .map_or([0.0; 2], |(_, peaks)| peaks)
    }

    /// Linear stereo peaks entering a track, return, or `master` effect chain.
    /// Missing IDs read as silence.
    pub fn chain_input(&self, id: &str) -> Stereo {
        if id == "master" {
            return self.master_chain_input;
        }
        MeterKey::from_id(id)
            .and_then(|key| {
                self.strips
                    .iter()
                    .zip(&self.chain_inputs)
                    .find(|((candidate, _), _)| *candidate == key)
                    .map(|(_, &peaks)| peaks)
            })
            .unwrap_or([0.0; 2])
    }

    /// Post-stage peaks and optional compressor gain reduction for one insert or bus effect.
    pub fn stage(&self, strip_id: &str, effect_id: &str) -> Option<StageReading> {
        let owner = owner_key(strip_id)?;
        self.stages[..self.stage_count]
            .iter()
            .find(|entry| entry.owner == owner && entry.id.as_str() == effect_id)
            .map(|entry| entry.reading())
    }

    /// Post-stage linear stereo peaks for one insert or bus effect. Missing stages read as silence.
    pub fn stage_level(&self, strip_id: &str, effect_id: &str) -> Stereo {
        self.stage(strip_id, effect_id)
            .map_or([0.0; 2], |reading| reading.peaks)
    }

    /// Real-time compressor gain reduction in nonpositive dB (before makeup) for a compressor stage.
    pub fn stage_reduction(&self, strip_id: &str, effect_id: &str) -> Option<f32> {
        self.stage(strip_id, effect_id)?.reduction_db
    }

    /// Gain reduction large enough to show on a compressor meter for one stage.
    pub fn visible_stage_reduction(&self, strip_id: &str, effect_id: &str) -> Option<f32> {
        self.stage(strip_id, effect_id)?.visible_reduction()
    }

    /// All metered stages belonging to a track, return, or `master`, in signal order.
    pub fn stages_for<'a>(
        &'a self,
        strip_id: &str,
    ) -> impl Iterator<Item = (&'a str, StageReading)> + 'a {
        let owner = owner_key(strip_id);
        self.stages[..self.stage_count]
            .iter()
            .filter(move |entry| owner.is_some_and(|key| entry.owner == key))
            .map(|entry| (entry.id.as_str(), entry.reading()))
    }

    /// Gain reduction large enough to show on the limiter meter.
    pub fn visible_reduction(&self) -> Option<f32> {
        limiter_reducing(self.reduction_db).then_some(self.reduction_db)
    }

    /// Whether any meter is above its display floor.
    pub fn active(&self) -> bool {
        self.visible_reduction().is_some()
            || above_floor(self.master)
            || above_floor(self.master_chain_input)
            || self
                .strips
                .iter()
                .zip(&self.chain_inputs)
                .any(|((key, levels), chain)| {
                    key.0 != 0 && (above_floor(*levels) || above_floor(*chain))
                })
            || self.stages[..self.stage_count].iter().any(|entry| {
                above_floor(entry.levels) || entry.reduction_db.is_some_and(limiter_reducing)
            })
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

fn normalize_reduction(db: f32) -> f32 {
    if !db.is_finite() || db >= 0.0 {
        0.0
    } else {
        db
    }
}

fn encode_reduction(reduction_db: Option<f32>) -> u32 {
    reduction_db.map_or(f32::NAN, normalize_reduction).to_bits()
}

fn decode_reduction(bits: u32) -> Option<f32> {
    let db = f32::from_bits(bits);
    (!db.is_nan()).then_some(db)
}

/// Stereo sample peaks and per-stage telemetry published by a single audio callback
/// and read lock-free by any thread.
#[derive(Debug)]
pub struct MeterBank {
    strips: [Slot; METER_SLOTS],
    master: [AtomicU32; 2],
    master_chain_input: [AtomicU32; 2],
    reduction: AtomicU32,
    stages: Box<[StageSlot]>,
    stage_count: AtomicU32,
    sequence: AtomicU64,
    active: AtomicBool,
}

#[derive(Debug, Default)]
struct Slot {
    key: AtomicU32,
    levels: [AtomicU32; 2],
    chain_input: [AtomicU32; 2],
}

#[derive(Debug, Default)]
struct StageSlot {
    owner: AtomicU32,
    id: [AtomicU64; 4],
    levels: [AtomicU32; 2],
    reduction: AtomicU32,
}

impl Default for MeterBank {
    fn default() -> Self {
        Self {
            strips: std::array::from_fn(|_| Slot::default()),
            master: Default::default(),
            master_chain_input: Default::default(),
            reduction: AtomicU32::default(),
            stages: (0..METER_STAGE_SLOTS)
                .map(|_| StageSlot::default())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            stage_count: AtomicU32::default(),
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

    /// Reads the latest peaks and per-stage telemetry. Only the reader allocates.
    pub fn read(&self) -> MeterReading {
        let mut frame = MeterFrame::default();
        self.read_into(&mut frame);
        let stages_of = |owner: u32| -> Vec<StageLevel> {
            frame.stages[..frame.stage_count]
                .iter()
                .filter(|entry| entry.owner == owner)
                .map(|entry| StageLevel {
                    id: entry.id.as_str().to_owned(),
                    left: entry.levels[0],
                    right: entry.levels[1],
                    reduction_db: entry.reduction_db,
                })
                .collect()
        };
        let strips = frame
            .strips
            .iter()
            .zip(&frame.chain_inputs)
            .filter(|((key, _), _)| key.0 != 0)
            .map(|(&(key, levels), &chain_input)| {
                level(key.id(), levels, chain_input, stages_of(key.0))
            })
            .collect();
        MeterReading {
            strips,
            master: level(
                "master".into(),
                frame.master,
                frame.master_chain_input,
                stages_of(MASTER_KEY),
            ),
            reduction_db: frame.reduction_db,
        }
    }

    /// Copies the latest peaks and per-stage telemetry into the caller's frame without allocating.
    pub fn read_into(&self, frame: &mut MeterFrame) {
        loop {
            let sequence = self.sequence.load(Acquire);
            if sequence.is_multiple_of(2) {
                for ((raw, chain), slot) in frame
                    .strips
                    .iter_mut()
                    .zip(&mut frame.chain_inputs)
                    .zip(&self.strips)
                {
                    *raw = (MeterKey(slot.key.load(Relaxed)), load(&slot.levels));
                    *chain = load(&slot.chain_input);
                }
                frame.master = load(&self.master);
                frame.master_chain_input = load(&self.master_chain_input);
                frame.reduction_db = f32::from_bits(self.reduction.load(Relaxed));
                let count = (self.stage_count.load(Relaxed) as usize).min(METER_STAGE_SLOTS);
                for (dst, slot) in frame.stages[..count].iter_mut().zip(&self.stages[..count]) {
                    *dst = StageEntry {
                        owner: slot.owner.load(Relaxed),
                        id: load_id(&slot.id),
                        levels: load(&slot.levels),
                        reduction_db: decode_reduction(slot.reduction.load(Relaxed)),
                    };
                }
                frame.stage_count = count;
                // If any read saw the next write, its opening fence makes the odd
                // sequence visible here. Retry rather than pair a key with stale levels.
                fence(Acquire);
                if self.sequence.load(Relaxed) == sequence {
                    return;
                }
            }
            spin_loop();
        }
    }

    pub(crate) fn begin_publish(
        &self,
        master: Stereo,
        master_chain_input: Stereo,
        reduction: f32,
        decay: f32,
    ) -> MeterWriter<'_> {
        let sequence = self.sequence.load(Relaxed);
        self.sequence.store(sequence.wrapping_add(1), Relaxed);
        fence(Release);
        let active =
            above_floor(master) || above_floor(master_chain_input) || limiter_reducing(reduction);
        MeterWriter {
            bank: self,
            sequence,
            master,
            master_chain_input,
            reduction,
            decay,
            strip_count: 0,
            stage_count: 0,
            active,
        }
    }
}

pub(crate) struct MeterWriter<'a> {
    bank: &'a MeterBank,
    sequence: u64,
    master: Stereo,
    master_chain_input: Stereo,
    reduction: f32,
    decay: f32,
    strip_count: usize,
    stage_count: usize,
    active: bool,
}

impl MeterWriter<'_> {
    pub(crate) fn strip(&mut self, peak: &mut Peak, chain_input: &mut Peak) {
        let levels = peak.finish(self.decay);
        let chain = chain_input.finish(self.decay);
        if let Some(slot) = self.bank.strips.get(self.strip_count) {
            store(&slot.levels, levels);
            store(&slot.chain_input, chain);
            slot.key.store(peak.key, Relaxed);
            self.active |= peak.key != 0 && (above_floor(levels) || above_floor(chain));
            self.strip_count += 1;
        }
    }

    pub(crate) fn stage(
        &mut self,
        owner: u32,
        id: StageId,
        peak: &mut Peak,
        reduction_db: Option<f32>,
    ) {
        let levels = peak.finish(self.decay);
        if self.stage_count < METER_STAGE_SLOTS {
            let slot = &self.bank.stages[self.stage_count];
            slot.owner.store(owner, Relaxed);
            store_id(&slot.id, id);
            store(&slot.levels, levels);
            slot.reduction
                .store(encode_reduction(reduction_db), Relaxed);
            self.active |= above_floor(levels)
                || reduction_db
                    .map(normalize_reduction)
                    .is_some_and(limiter_reducing);
            self.stage_count += 1;
        }
    }

    pub(crate) fn finish(self) {
        for slot in &self.bank.strips[self.strip_count..] {
            slot.key.store(0, Relaxed);
            store(&slot.chain_input, [0.0; 2]);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "stage_count is capped at METER_STAGE_SLOTS (1024)"
        )]
        self.bank
            .stage_count
            .store(self.stage_count as u32, Relaxed);
        store(&self.bank.master, self.master);
        store(&self.bank.master_chain_input, self.master_chain_input);
        self.bank.reduction.store(self.reduction.to_bits(), Relaxed);
        self.bank
            .sequence
            .store(self.sequence.wrapping_add(2), Release);
        self.bank.active.store(self.active, Release);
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

fn load_id(words: &[AtomicU64; 4]) -> StageId {
    StageId::from_words(words.each_ref().map(|word| word.load(Relaxed)))
}

fn store_id(words: &[AtomicU64; 4], id: StageId) {
    for (dst, word) in words.iter().zip(id.to_words()) {
        dst.store(word, Relaxed);
    }
}

fn level(
    id: String,
    [left, right]: Stereo,
    chain_input: Stereo,
    stages: Vec<StageLevel>,
) -> StripLevel {
    StripLevel {
        id,
        left,
        right,
        chain_input,
        stages,
    }
}

#[derive(Debug, Default)]
pub(crate) struct Peak {
    key: u32,
    current: Stereo,
    previous: Stereo,
}

impl Peak {
    pub(crate) fn new(id: &str, kind: char) -> Self {
        let key = MeterKey::with_kind(id, kind).unwrap_or_default().0;
        Self {
            key,
            ..Self::default()
        }
    }

    pub(crate) const fn key(&self) -> u32 {
        self.key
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
        let mut chain_input = Peak::default();
        for (right, master, reduction, active) in [
            (0.0, [0.0; 2], 0.0, false),
            (2.0 * METER_FLOOR, [0.0; 2], 0.0, true),
            (METER_FLOOR, [0.0; 2], 0.0, false),
            (0.0, [0.01, 0.0], 0.0, true),
            (0.0, [0.0; 2], -0.2, true),
            (0.0, [0.0; 2], -0.01, false),
        ] {
            peak.add([0.0, right]);
            let mut writer = bank.begin_publish(master, [0.0; 2], reduction, 0.0);
            writer.strip(&mut peak, &mut chain_input);
            writer.finish();
            assert_eq!(bank.active(), active);
            assert_eq!(bank.read().active(), active);
        }
    }
}
