# e19s06: Shift the pitch of audio without changing its speed

## Requirements
ADDED: **After:** ff-dsp can shift a stereo PCM buffer by −1200 to +1200 cents and return a buffer of the same rate and frame count, so a loop keeps its tempo and length while its pitch moves.

- New `crates/ff-dsp/src/shift.rs`, exported from `crates/ff-dsp/src/lib.rs` as `pub use shift::{MAX_SHIFT_CENTS, shift_pitch}`:
  - `pub const MAX_SHIFT_CENTS: i32 = 1200`.
  - `pub fn shift_pitch(pcm: &Pcm, cents: i32) -> Pcm` (`Pcm` from crates/ff-dsp/src/audio.rs). `cents == 0` returns a clone, bit for bit. Values beyond ±`MAX_SHIFT_CENTS` are clamped (callers validate first and document it). The result has `pcm.rate` and exactly `pcm.frames.len()` frames, samples clamped to [−1, 1] like `resample` (crates/ff-engine/src/media/rate.rs:10).
- Method, with ratio `r = 2^(cents / 1200)`:
  1. Resample by `1 / r` with rubato's `Async::new_sinc` (`FixedAsync::Input`, sinc length 128, cutoff 0.95, Blackman–Harris window), which raises the pitch by `r` and shortens the buffer to `len / r`. An FFT resampler (`rubato::Fft`, as in rate.rs) needs integer rates and is not used here because `r` is irrational.
  2. Time-stretch the result by `r` back to the original frame count with a phase vocoder: Hann windows of 4096 frames at 44.1 and 48 kHz and 8192 at 96 kHz (the next power of two at or above 85 ms for other rates), synthesis hop of a quarter window, analysis positions advancing by `hop / r` and rounded to whole frames with the true rounded hop used for the phase advance; overlap-add normalised by the summed squared window; input padded by half a window at both ends so onsets stay in place.
  3. Identity phase locking (Laroche and Dolson): peaks are bins whose magnitude in the mid channel (L + R) exceeds their two neighbours on each side; each peak's phase advances by its instantaneous frequency, and every other bin takes the phase rotation of the peak whose region it lies in.
  4. Both channels share the rotations computed from the mid channel (use the stronger channel for a bin when the mid cancels), so the phase difference between left and right is kept and a centred (L = R) file stays exactly centred.
  - All buffers are allocated once per call; the FFT planner comes from realfft, as in crates/ff-dsp/src/measure.rs. The function is pure and deterministic: the same input and cents give the same output bits.
- crates/ff-dsp/Cargo.toml gains `rubato.workspace = true`; rubato 5.1 is already in `[workspace.dependencies]` and `Cargo.lock` (used by crates/ff-engine/src/media/rate.rs), so no new crate enters the graph.
- No command, model or engine change in this story; e19s07 calls `shift_pitch` from the audio cache.

Reason for Depth: the shifter is a standalone DSP function with a fixed contract (same length, same rate, pitch times `r`), so the cache, render and live paths in e19s07 can treat a shifted clip as just another PCM buffer and the audio thread never changes.

Rejected design: (1) Rubber Band through a Rust binding: GPL-2.0-or-later, and deny.toml allows no GPL licence. (2) signalsmith-stretch 0.1.3: a C++ build with bindgen 0.70 beside the workspace's bindgen 0.72.1 and an `unsafe impl Sync` on a type mutated through `&self` [SUS]. (3) audio-stretch 0.1.0: a single release published 2026-12-02 [SUS]. (4) Real-time shifting on the audio thread: it would allocate or need per-voice vocoder state in crates/ff-dsp/src/audio.rs lanes and would make live and offline output differ at seeks; pre-rendering keeps one code path. (5) Plain resampling: it changes length and tempo, which the user ruled out.

Impact: new `crates/ff-dsp/src/shift.rs`; `crates/ff-dsp/src/lib.rs` (module and export); `crates/ff-dsp/Cargo.toml` (workspace rubato); `Cargo.lock` gains rubato as an ff-dsp dependency only. Dependents: none yet; e19s07 is the first caller. `cargo deny` and `cargo shear` must stay clean. Test gap: nothing in ff-dsp measures pitch of a processed buffer except `PitchDetector` (crates/ff-dsp/src/pitch.rs, MIDI 36–84, 32–96 kHz), which the tests reuse for tones in that range.

About 380 authored lines including tests.

Accepted limits: Transients can smear by up to a quarter window (about 21 ms at 48 kHz), even when the click peak meets the 5 ms timing target. The vocoder automatically resets phase across all bins in both channels on a sharp, broadband rise in total spectral magnitude. Shifted vocals change formants (chipmunk or giant voice at large shifts). No user-facing transient or formant mode. Shifts are limited to one octave each way. Quality targets: a pure tone's pitch within 3 cents and its RMS within 1 dB, and a tone with tremolo within 1 dB in each measured block. Target at most 3 seconds for the specified 30-second reference input on the performance test host in release mode. This is a budget, not a timeout on arbitrary project media.

## 17. Acceptance
- New `crates/ff-dsp/tests/pitch_shift.rs` (48 kHz unless stated): a 220 Hz sine shifted by +700, −500, +1200 and −1200 cents measures 329.6, 164.8, 440 and 110 Hz within 3 cents by `PitchDetector`; the frame count is unchanged for 0.01 s, 1 s and 3.3 s inputs; RMS of the sustained part is within 1 dB of the input; `cents == 0` returns identical bits; a click every 0.5 s keeps every onset within 5 ms of its input time after a +500 cent shift; a centred input (L = R) stays exactly centred; silence stays silent; the same call twice gives identical bits; at 44.1 kHz and 96 kHz a +300 cent shift is within 3 cents; ±5000 cents behaves like ±1200.
- In `pitch_shift`, a stereo 220 Hz sine with 0.3 amplitude and tremolo keeps its RMS within 1 dB of the input in each 10 ms block over the middle 2 s of a 4 s clip after a +500 cent shift. Test 5 Hz at depths 0.3 and 0.6, and 8 Hz at depth 0.3.
- New `crates/ff-dsp/tests/pitch_shift_speed.rs`, enable the timing assertion in release only (not on slow debug CI runs): a 30-second stereo 48 kHz noise buffer shifts by −185 cents in under 3 seconds.
- The public `ff_dsp::shift_pitch` path is demonstrated end to end on a loop buffer patterned with both notes and pulse markers: frequency changes, measured pulse spacing does not, and anti-phase stereo does not vanish. `pitch_shift` covers this independent of the later project edit.
- `bash tools/check.sh deny shear` passes with rubato inherited into ff-dsp.
