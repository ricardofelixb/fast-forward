# Synthetic pitch measurements

Both detectors passed the accuracy and rejection gates. Fast Forward uses YIN as planned. It found all 10,440 voiced windows within 35 cents, with a worst error of 9.86 cents. Its slowest measured window took 5.643 ms against a 10 ms hop. These results cover one sustained synthetic fundamental, not human recordings or device latency.

## Fixtures and scoring

The [test harness](../../../../crates/ff-dsp/tests/hum_pitch.rs) generates mono `f32` PCM. It tests MIDI 36 through 84 and detunes each semitone by −20 and +20 cents, omitting only detunings outside the range. This gives 145 pitches per rate and timbre. Frequency is `440 * 2^((midi - 69) / 12)`. At sample `n`, phase `p` is `2π * hz * n / rate + 0.37` radians.

- Sine: `0.5 * sin(p)`.
- Stack: `0.5 * (0.3 * sin(p) + 0.6 * sin(2p) + 0.1 * sin(3p))`.
- Stack plus noise: the same stack plus seeded white noise. Reset the `u32` seed to 41 per fixture, then advance it with `seed = 1664525 * seed + 1013904223` modulo `2^32`. Each noise sample is `seed / 2^31 - 1`. Scale noise by `sqrt(sum(signal²) / sum(noise²)) / 10` before converting to PCM for +20 dB signal-to-noise over the fixture.
- Silence and noise alone: two seconds of zeros and two seconds of the same generator at its native [−1, 1) amplitude.

Both detectors get exactly the same frames. Let `W` and `H` be the 64 ms window and 10 ms hop, rounded to input frames. Score six voiced decisions at exclusive frame ends `W + k*H` for `k = 0..5`, starting with the first full window. Score the unvoiced fixtures at `k = 0..193`.

| Rate in Hz | W | H | Voiced frame ends, first to last | Unvoiced frame ends, first to last |
| ---: | ---: | ---: | --- | --- |
| 32000 | 2048 | 320 | 2048 to 3648 | 2048 to 63808 |
| 44100 | 2822 | 441 | 2822 to 5027 | 2822 to 87935 |
| 48000 | 3072 | 480 | 3072 to 5472 | 3072 to 95712 |
| 96000 | 6144 | 960 | 6144 to 10944 | 6144 to 191424 |

Both candidates require RMS ≥ −48 dBFS and clarity ≥ 0.75. RMS is `20 * log10(sqrt(mean(sample²)))` over the whole window. YIN compares the same number of pairs at each lag and takes the first deep enough minimum of its cumulative-mean normalized difference. Clarity is one minus that difference. McLeod takes one peak per positive lobe of its normalized square difference function after the initial lobe. It uses the first in-range peak that also reaches 90% of the strongest in-range peak. Its clarity is the normalized peak. The scores are not probabilities. Both interpolate the lag with its neighbors and bound the result to the MIDI range. The production estimator uses the full input rate without a decimation filter. Note attack and hold rules belong to [the next story](e12s02-synthetic-notes.md).

Rejections count as voiced misses. An accepted guess within 35 cents of any nonzero whole-octave displacement counts as an octave error. A detector needs at least 98% hits in every rate and timbre cell, no octave errors and no accepted silence or noise windows.

| Detector | Hz | Timbre | Decision frames | Within 35 cents | Rejected | Octave errors | Max accepted cents |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| YIN | 32000 | sine | 870 | 870 | 0 | 0 | 0.88 |
| McLeod | 32000 | sine | 870 | 870 | 0 | 0 | 0.05 |
| YIN | 32000 | stack | 870 | 870 | 0 | 0 | 0.81 |
| McLeod | 32000 | stack | 870 | 870 | 0 | 0 | 0.13 |
| YIN | 32000 | stack + noise | 870 | 870 | 0 | 0 | 4.57 |
| McLeod | 32000 | stack + noise | 870 | 870 | 0 | 0 | 3.42 |
| YIN | 44100 | sine | 870 | 870 | 0 | 0 | 0.43 |
| McLeod | 44100 | sine | 870 | 870 | 0 | 0 | 0.02 |
| YIN | 44100 | stack | 870 | 870 | 0 | 0 | 0.44 |
| McLeod | 44100 | stack | 870 | 870 | 0 | 0 | 0.06 |
| YIN | 44100 | stack + noise | 870 | 870 | 0 | 0 | 5.17 |
| McLeod | 44100 | stack + noise | 870 | 870 | 0 | 0 | 3.62 |
| YIN | 48000 | sine | 870 | 870 | 0 | 0 | 0.37 |
| McLeod | 48000 | sine | 870 | 870 | 0 | 0 | 0.02 |
| YIN | 48000 | stack | 870 | 870 | 0 | 0 | 0.37 |
| McLeod | 48000 | stack | 870 | 870 | 0 | 0 | 0.04 |
| YIN | 48000 | stack + noise | 870 | 870 | 0 | 0 | 4.88 |
| McLeod | 48000 | stack + noise | 870 | 870 | 0 | 0 | 3.97 |
| YIN | 96000 | sine | 870 | 870 | 0 | 0 | 0.09 |
| McLeod | 96000 | sine | 870 | 870 | 0 | 0 | 0.00 |
| YIN | 96000 | stack | 870 | 870 | 0 | 0 | 0.09 |
| McLeod | 96000 | stack | 870 | 870 | 0 | 0 | 0.01 |
| YIN | 96000 | stack + noise | 870 | 870 | 0 | 0 | 9.86 |
| McLeod | 96000 | stack + noise | 870 | 868 | 2 | 0 | 3.88 |

Unvoiced windows accepted:

| Hz | Frames per fixture | YIN silence | YIN noise | McLeod silence | McLeod noise |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 32000 | 194 | 0 | 0 | 0 | 0 |
| 44100 | 194 | 0 | 0 | 0 | 0 |
| 48000 | 194 | 0 | 0 | 0 | 0 |
| 96000 | 194 | 0 | 0 | 0 | 0 |

## Release processing time

Measured on an Intel Core i9-14900KF, Linux x86-64, with rustc 1.100.1 and the default Cargo release profile. The timing run pinned the test to logical CPU 0. For each rate and detector, the test warmed up on four windows from each fixture, then timed every window in two seconds of the noisy MIDI 36 stack and two seconds of white noise alone. These exercise the longest lags. The timer covers estimation and excludes fixture generation and window slicing. Elapsed time includes any scheduling interruptions. The 32.673 ms McLeod maximum is kept in the table. All measured YIN windows fit within a hop at each rate. This is not a real-time guarantee or a CI time assertion.

| Detector | Hz | Fixture | Windows | Mean ms | Max ms | 10 ms minus max |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| YIN | 32000 | MIDI 36 stack + noise | 194 | 0.568 | 0.635 | 9.365 |
| McLeod | 32000 | MIDI 36 stack + noise | 194 | 0.461 | 0.721 | 9.279 |
| YIN | 32000 | noise only | 194 | 0.436 | 0.599 | 9.401 |
| McLeod | 32000 | noise only | 194 | 0.415 | 0.512 | 9.488 |
| YIN | 44100 | MIDI 36 stack + noise | 194 | 0.797 | 1.082 | 8.918 |
| McLeod | 44100 | MIDI 36 stack + noise | 194 | 0.780 | 0.961 | 9.039 |
| YIN | 44100 | noise only | 194 | 0.795 | 0.986 | 9.014 |
| McLeod | 44100 | noise only | 194 | 0.779 | 0.897 | 9.103 |
| YIN | 48000 | MIDI 36 stack + noise | 194 | 0.939 | 0.953 | 9.047 |
| McLeod | 48000 | MIDI 36 stack + noise | 194 | 0.913 | 0.948 | 9.052 |
| YIN | 48000 | noise only | 194 | 0.940 | 0.989 | 9.011 |
| McLeod | 48000 | noise only | 194 | 0.921 | 0.969 | 9.031 |
| YIN | 96000 | MIDI 36 stack + noise | 194 | 3.892 | 5.643 | 4.357 |
| McLeod | 96000 | MIDI 36 stack + noise | 194 | 3.703 | 6.264 | 3.736 |
| YIN | 96000 | noise only | 194 | 3.766 | 4.228 | 5.772 |
| McLeod | 96000 | noise only | 194 | 4.180 | 32.673 | -22.673 |

Reproduce from the repository root. Choose an available CPU for `taskset` on Linux, or omit it.

```sh
FF_PITCH_MATRIX_REPORT=/tmp/ff-e12s01-matrix.md \
  cargo test --release --locked -p ff-dsp --test hum_pitch hum_pitch_matrix -- --exact
FF_PITCH_TIMING_REPORT=/tmp/ff-e12s01-timing.md \
  taskset -c 0 cargo test --release --locked -p ff-dsp --test hum_pitch hum_pitch_timing -- --ignored
```

Neither detector adds a package. `bash tools/check.sh deny` passed against the unchanged lockfile.
