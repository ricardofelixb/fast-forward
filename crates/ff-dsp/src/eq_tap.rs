use std::{
    fmt,
    hint::spin_loop,
    sync::{
        Mutex,
        atomic::{
            AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
            fence,
        },
    },
};

use crate::{
    SAMPLE_RATE,
    effects::Stereo,
    meter::MeterKey,
    spectrum::{Spectrum, SpectrumReading, ThirdOctaves, analyze_window},
};

/// Number of mono post-EQ samples retained by the live watched-EQ spectrum tap.
pub const LIVE_SPECTRUM_WINDOW: usize = 4096;

/// Lock-free post-EQ sample tap for a single watched track EQ insert.
///
/// The UI or session thread selects `(track_id, insert_id)` (or clears it to `None`),
/// the audio callback writes post-EQ mono samples without allocating or locking,
/// and any reader thread snapshots the ring lock-free to compute live 31-band levels.
pub struct EqSpectrumTap {
    target_lock: Mutex<()>,
    target_seq: AtomicU64,
    target: AtomicU64,
    samples: Box<[AtomicU32]>,
    write_pos: AtomicU32,
    valid_len: AtomicU32,
    sample_rate: AtomicU32,
    buffer_generation: AtomicU64,
    sequence: AtomicU64,
}

impl fmt::Debug for EqSpectrumTap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EqSpectrumTap")
            .field("target", &self.target())
            .field("valid_len", &self.valid_len.load(Relaxed))
            .field("sample_rate", &self.sample_rate.load(Relaxed))
            .finish_non_exhaustive()
    }
}

impl Default for EqSpectrumTap {
    fn default() -> Self {
        Self {
            target_lock: Mutex::new(()),
            target_seq: AtomicU64::default(),
            target: AtomicU64::default(),
            samples: (0..LIVE_SPECTRUM_WINDOW)
                .map(|_| AtomicU32::default())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            write_pos: AtomicU32::default(),
            valid_len: AtomicU32::default(),
            sample_rate: AtomicU32::default(),
            buffer_generation: AtomicU64::default(),
            sequence: AtomicU64::default(),
        }
    }
}

impl EqSpectrumTap {
    /// Watches one track EQ insert by project IDs (`tN`, `iM`), replacing any previous watch.
    ///
    /// Returns `false` (and clears the watch) if either ID is invalid.
    pub fn watch(&self, track_id: &str, insert_id: &str) -> bool {
        if let Some(packed) = pack_target(track_id, insert_id) {
            self.write_target(packed);
            true
        } else {
            self.clear();
            false
        }
    }

    /// Stops watching any EQ insert and invalidates previously captured samples.
    pub fn clear(&self) {
        self.write_target(0);
    }

    /// Selects a track EQ insert to watch, or clears the watch when `None`.
    pub fn set_target(&self, target: Option<(&str, &str)>) {
        match target {
            Some((track_id, insert_id)) => {
                let _valid = self.watch(track_id, insert_id);
            }
            None => self.clear(),
        }
    }

    /// Returns the currently watched `(track_id, insert_id)`, if any.
    pub fn target(&self) -> Option<(String, String)> {
        let (_, packed) = self.read_target()?;
        let (track, insert) = unpack_target(packed)?;
        Some((format!("t{track}"), format!("i{insert}")))
    }

    /// Snapshots the latest chronological mono samples for the currently watched EQ.
    ///
    /// Returns `Some((sample_count, sample_rate))` written into `out[..sample_count]`,
    /// or `None` when unwatched or before any samples have been captured for this watch.
    pub fn read_samples(&self, out: &mut [f32; LIVE_SPECTRUM_WINDOW]) -> Option<(usize, u32)> {
        let (target_gen, target) = self.read_target()?;
        if target == 0 {
            return None;
        }
        loop {
            let sequence = self.sequence.load(Acquire);
            if sequence.is_multiple_of(2) {
                let buf_gen = self.buffer_generation.load(Relaxed);
                let valid_len = (self.valid_len.load(Relaxed) as usize).min(LIVE_SPECTRUM_WINDOW);
                let write_pos = (self.write_pos.load(Relaxed) as usize) % LIVE_SPECTRUM_WINDOW;
                let rate = self.sample_rate.load(Relaxed);
                let ready = buf_gen == target_gen && valid_len > 0 && rate > 0;
                if ready {
                    let start =
                        (write_pos + LIVE_SPECTRUM_WINDOW - valid_len) % LIVE_SPECTRUM_WINDOW;
                    let first_len = valid_len.min(LIVE_SPECTRUM_WINDOW - start);
                    for (dst, src) in out[..first_len]
                        .iter_mut()
                        .zip(&self.samples[start..start + first_len])
                    {
                        *dst = f32::from_bits(src.load(Relaxed));
                    }
                    let second_len = valid_len - first_len;
                    for (dst, src) in out[first_len..valid_len]
                        .iter_mut()
                        .zip(&self.samples[..second_len])
                    {
                        *dst = f32::from_bits(src.load(Relaxed));
                    }
                }
                fence(Acquire);
                if self.sequence.load(Relaxed) == sequence {
                    return ready.then_some((valid_len, rate));
                }
            }
            spin_loop();
        }
    }

    /// Convenience one-shot read that computes 31-band spectrum levels from the tap.
    ///
    /// Prefer [`LiveSpectrum::read`] when polling repeatedly at UI frame rates.
    pub fn read_spectrum(&self) -> Option<SpectrumReading> {
        let mut samples = boxed_window();
        let (len, rate) = self.read_samples(&mut samples)?;
        Some(live_spectrum(&samples[..len], rate))
    }

    fn write_target(&self, packed: u64) {
        let _guard = self
            .target_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.target.load(Relaxed) == packed {
            return;
        }
        let seq = self.target_seq.load(Relaxed);
        self.target_seq.store(seq.wrapping_add(1), Relaxed);
        fence(Release);
        self.target.store(packed, Relaxed);
        self.target_seq.store(seq.wrapping_add(2), Release);
    }

    fn read_target(&self) -> Option<(u64, u64)> {
        let seq = self.target_seq.load(Acquire);
        if !seq.is_multiple_of(2) {
            return None;
        }
        let target = self.target.load(Relaxed);
        fence(Acquire);
        (self.target_seq.load(Relaxed) == seq).then_some((seq, target))
    }
}

/// Reusable 31-band live spectrum analyzer for [`EqSpectrumTap`].
///
/// Reuses its FFT plan, third-octave filter weights, and scratch sample buffer across frames.
pub struct LiveSpectrum {
    spectrum: Spectrum,
    bands: ThirdOctaves,
    rate: u32,
    scratch: Box<[f32; LIVE_SPECTRUM_WINDOW]>,
}

impl fmt::Debug for LiveSpectrum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveSpectrum")
            .field("rate", &self.rate)
            .field("window", &LIVE_SPECTRUM_WINDOW)
            .finish_non_exhaustive()
    }
}

impl Default for LiveSpectrum {
    fn default() -> Self {
        Self::new(SAMPLE_RATE)
    }
}

impl LiveSpectrum {
    /// Prepares a reusable 31-band analyzer at `rate` Hz.
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        Self {
            spectrum: Spectrum::new(LIVE_SPECTRUM_WINDOW),
            bands: ThirdOctaves::new(LIVE_SPECTRUM_WINDOW, rate),
            rate,
            scratch: boxed_window(),
        }
    }

    /// Computes 31-band third-octave spectrum levels from `0..=LIVE_SPECTRUM_WINDOW` mono samples.
    pub fn analyze(&mut self, samples: &[f32], rate: u32) -> SpectrumReading {
        let rate = rate.max(1);
        if rate != self.rate {
            self.bands = ThirdOctaves::new(LIVE_SPECTRUM_WINDOW, rate);
            self.rate = rate;
        }
        let slice = if samples.len() > LIVE_SPECTRUM_WINDOW {
            &samples[samples.len() - LIVE_SPECTRUM_WINDOW..]
        } else {
            samples
        };
        analyze_window(&mut self.spectrum, &self.bands, slice, rate)
    }

    /// Snapshots `tap` and computes 31-band levels, returning `None` when unwatched or empty.
    pub fn read(&mut self, tap: &EqSpectrumTap) -> Option<SpectrumReading> {
        let (len, rate) = tap.read_samples(&mut self.scratch)?;
        let rate = rate.max(1);
        if rate != self.rate {
            self.bands = ThirdOctaves::new(LIVE_SPECTRUM_WINDOW, rate);
            self.rate = rate;
        }
        Some(analyze_window(
            &mut self.spectrum,
            &self.bands,
            &self.scratch[..len],
            rate,
        ))
    }
}

/// Computes 31-band third-octave spectrum levels from a mono sample buffer.
pub fn live_spectrum(samples: &[f32], rate: u32) -> SpectrumReading {
    let mut analyzer = LiveSpectrum::new(rate);
    analyzer.analyze(samples, rate)
}

#[derive(Debug)]
pub(crate) struct EqTapRecorder {
    samples: Box<[f32]>,
    generation: u64,
    target_track: u32,
    target_insert: u64,
    write_pos: usize,
    len: usize,
    new_samples: usize,
    reset_pending: bool,
}

impl EqTapRecorder {
    pub(crate) fn new() -> Self {
        Self {
            samples: vec![0.0_f32; LIVE_SPECTRUM_WINDOW].into_boxed_slice(),
            generation: 0,
            target_track: 0,
            target_insert: 0,
            write_pos: 0,
            len: 0,
            new_samples: 0,
            reset_pending: false,
        }
    }

    pub(crate) fn sync(&mut self, tap: &EqSpectrumTap) {
        let seq = tap.target_seq.load(Acquire);
        if seq == self.generation || !seq.is_multiple_of(2) {
            return;
        }
        let target = tap.target.load(Relaxed);
        fence(Acquire);
        if tap.target_seq.load(Relaxed) != seq {
            return;
        }
        self.generation = seq;
        if let Some((track, insert)) = unpack_target(target) {
            self.target_track = track;
            self.target_insert = u64::from(insert);
        } else {
            self.target_track = 0;
            self.target_insert = 0;
        }
        self.write_pos = 0;
        self.len = 0;
        self.new_samples = 0;
        self.reset_pending = true;
    }

    pub(crate) const fn matches_track(&self, track_key: u32) -> bool {
        self.target_track != 0 && self.target_track == track_key
    }

    pub(crate) const fn matches_insert(&self, insert_id: u64) -> bool {
        self.target_insert == insert_id
    }

    pub(crate) fn push(&mut self, [left, right]: Stereo) {
        let mono = left.midpoint(right);
        self.samples[self.write_pos] = if mono.is_finite() { mono } else { 0.0 };
        self.write_pos = (self.write_pos + 1) % LIVE_SPECTRUM_WINDOW;
        self.len = (self.len + 1).min(LIVE_SPECTRUM_WINDOW);
        self.new_samples = self.new_samples.saturating_add(1);
    }

    pub(crate) fn publish(&mut self, tap: &EqSpectrumTap, frames: usize, rate: u32) {
        if self.target_track == 0 {
            if self.reset_pending {
                self.publish_cleared(tap, rate);
                self.reset_pending = false;
            }
            return;
        }
        if frames > 0 && self.new_samples == 0 {
            // The watched track or EQ insert was not executed in this callback (e.g. removed
            // or non-EQ). Clear so readers do not freeze on stale bars.
            if self.len > 0 || self.reset_pending {
                self.len = 0;
                self.write_pos = 0;
                self.publish_cleared(tap, rate);
                self.reset_pending = false;
            }
            return;
        }
        if self.new_samples == 0 && !self.reset_pending {
            return;
        }
        let to_copy = if self.reset_pending || self.new_samples >= LIVE_SPECTRUM_WINDOW {
            self.len
        } else {
            self.new_samples.min(self.len)
        };
        let sequence = tap.sequence.load(Relaxed);
        tap.sequence.store(sequence.wrapping_add(1), Relaxed);
        fence(Release);
        if to_copy > 0 {
            let start = (self.write_pos + LIVE_SPECTRUM_WINDOW - to_copy) % LIVE_SPECTRUM_WINDOW;
            let first_len = to_copy.min(LIVE_SPECTRUM_WINDOW - start);
            for (dst, &src) in tap.samples[start..start + first_len]
                .iter()
                .zip(&self.samples[start..start + first_len])
            {
                dst.store(src.to_bits(), Relaxed);
            }
            let second_len = to_copy - first_len;
            for (dst, &src) in tap.samples[..second_len]
                .iter()
                .zip(&self.samples[..second_len])
            {
                dst.store(src.to_bits(), Relaxed);
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "ring buffer positions and lengths are bounded by LIVE_SPECTRUM_WINDOW (4096)"
        )]
        {
            tap.write_pos.store(self.write_pos as u32, Relaxed);
            tap.valid_len.store(self.len as u32, Relaxed);
        }
        tap.sample_rate.store(rate, Relaxed);
        tap.buffer_generation.store(self.generation, Relaxed);
        tap.sequence.store(sequence.wrapping_add(2), Release);
        self.new_samples = 0;
        self.reset_pending = false;
    }

    fn publish_cleared(&self, tap: &EqSpectrumTap, rate: u32) {
        let sequence = tap.sequence.load(Relaxed);
        tap.sequence.store(sequence.wrapping_add(1), Relaxed);
        fence(Release);
        tap.write_pos.store(0, Relaxed);
        tap.valid_len.store(0, Relaxed);
        tap.sample_rate.store(rate, Relaxed);
        tap.buffer_generation.store(self.generation, Relaxed);
        tap.sequence.store(sequence.wrapping_add(2), Release);
    }
}

fn boxed_window() -> Box<[f32; LIVE_SPECTRUM_WINDOW]> {
    vec![0.0_f32; LIVE_SPECTRUM_WINDOW]
        .into_boxed_slice()
        .try_into()
        .expect("allocated buffer matches LIVE_SPECTRUM_WINDOW")
}

fn pack_target(track_id: &str, insert_id: &str) -> Option<u64> {
    let track = MeterKey::with_kind(track_id, 't')?.raw();
    let insert = insert_id
        .strip_prefix('i')?
        .parse::<u32>()
        .ok()
        .filter(|&id| id > 0)?;
    Some((u64::from(track) << 32) | u64::from(insert))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "packed target holds a 32-bit track key in the high half and 32-bit insert ID in the low half"
)]
fn unpack_target(packed: u64) -> Option<(u32, u32)> {
    (packed != 0).then_some(((packed >> 32) as u32, packed as u32))
}
