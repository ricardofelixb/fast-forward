# e12s01: Measure a sung fundamental without a device

## Requirements
ADDED: In ff-dsp a caller supplies mono f32 frames plus actual rate and gets a finite frequency, clarity and RMS or no pitch. No e11 imports, device, IPC or song clock. Reason for depth: both the synthetic harness and the streaming worker need the same deterministic estimator.

Use a 64 ms trailing window, 10 ms hop in input frames, search MIDI 36..84 inclusive with lag margin for interpolation at the endpoints. Support 32..96 kHz inclusive; refuse unsupported rates rather than silently guessing. RMS dBFS is 20 log10 of normalized RMS. Reject nonfinite input and zero energy. Follow detector-options.md; measure both candidates with equivalent gates and retain the comparison table, generator recipe and selected thresholds in developer docs.

Accepted limits: one sustained fundamental, not an accuracy claim on human recordings.

## 17. Acceptance
Generate original fixed-phase sinusoids, harmonic stacks with amplitudes 0.3:0.6:0.1, and the same stacks with seeded white noise at +20 dB signal/noise. At 32000, 44100, 48000 and 96000 Hz test every semitone 36..84; include off-centre tones ±20 cents inside the range. Score all steady windows after warmup: at least 98% within 35 cents in each rate/timbre cell, no accepted octave errors, and no accepted frames in two seconds each of silence and seeded white noise alone. Count rejections as misses on voiced frames. Include split-block replay in s02. Publish actual results, never expected results relabeled as measurements. Compare processing time to the 10 ms hop on the implementation machine in release mode, not a wall-clock CI assertion; do not advance to live integration if steady processing cannot keep pace at each rate.
