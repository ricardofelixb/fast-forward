# Replaying singing into Hum to MIDI

Audio and annotations: Rachel M. Bittner, Katherine Pasalo, Juan José Bosch,
Gabriel Meseguer-Brocal, and David Rubinstein, *vocadito: A dataset of solo vocals
with f0, note, and lyric annotations* (2021), [paper](https://arxiv.org/abs/2110.05580),
[dataset v3](https://zenodo.org/records/5578807). Supply your own `vocadito.zip`;
no audio or annotations are checked in. The archive used below has SHA-256
`e0d6b99d3f9c594afe5ae5c4d7bdacebe569e53b809e90b89d1c771c4f9990e3`.

## Reproduce

From the fixed checkout, with locked Cargo dependencies already cached, Python
3 and FFmpeg installed, and `vocadito.zip` already downloaded:

```bash
archive=/path/to/vocadito.zip
work=$(mktemp -d)
mkdir -p "$work/before"
git archive f10734c | tar -x -C "$work/before"
mkdir -p "$work/before/crates/ff-dsp/examples"
cp crates/ff-dsp/examples/singing_replay.rs "$work/before/crates/ff-dsp/examples/"
CARGO_TARGET_DIR="$work/before-target" cargo build --offline --locked --release \
  -p ff-dsp --example singing_replay --manifest-path "$work/before/Cargo.toml"
CARGO_TARGET_DIR="$work/after-target" cargo build --offline --locked --release \
  -p ff-dsp --example singing_replay
before="$work/before-target/release/examples/singing_replay"
after="$work/after-target/release/examples/singing_replay"
python3 tools/singing-score.py "$archive" "$before" "$after" "$work/clean"
python3 tools/singing-score.py "$archive" "$before" "$after" "$work/click" --bleed-db -12
```

FFmpeg converts the recordings to mono 48 kHz; both builds get identical
64-frame blocks and timestamp starts at the decision frame, without latency
compensation. The click replay adds FF's 120 BPM pulse at −12 dB relative to its
own output (−24 dBFS peak in the capture mix). It is not an acoustic simulation.
`--group investigation` replays only clip 10. The clip 10 CSV traces show raw
pitch estimates, clarity and energy on the hop grid once the full history is
available; the `.edges` files show what the note stream actually emitted.

## What changed and why

Clip 10 gave 52 starts on `f10734c`; annotators A1 and A2 marked 35 and 27.
Both mark one note around MIDI 47 from 3.972 s through 4.516 s. Around 4.224 s
and 4.234 s, estimated MIDI 46.30 and 46.31 had clarity above .99 and nearly
constant energy. The note stream emitted 46 at 4.234 s and 47 again at 4.274 s.
Neither start occurs after the fix: a neighboring key now needs longer
agreement if the pitch is less than a step from the held center.

Both annotators mark a repeated MIDI 54 around 2.003 s. The baseline stayed on
54 despite a dip and rebound in the newest samples and clear estimates around
54 on either side. The note stream now detects voiced reattacks in the hop
energy without using silence as a reattack cue. The fresh samples must still
match the held vowel while the attack is loud. The reference samples must
come from before the rise so a click cannot match itself. The comparison
checks two phases and their inverses so a new syllable can change phase.
Clip 10 still isn't clean there: the fixed build
briefly switches to 53 at 1.984 s before returning to 54 at 2.064 s. A
controlled same-key repeat regression isolates the reattack case.

Both mark a low note around MIDI 48.3 near 7.279 s. The baseline was still
estimating around 50 at 7.304–7.314 s, emitted 50 at 7.314 s, then emitted 48
at 7.364 s. With shorter trailing windows for clear midrange estimates, it
skips the extra start and emits 48 at 7.354 s. Less periodic and lower input
can still use the full 64 ms window. Both shorter searches require at least
0.88 clarity when the octave below is outside their range. This prevents a
steady bass note with a strong second harmonic from flipping octaves.

## Results

Starts are matched one-to-one in time order (±100 ms, ±0.8 semitone). The scorer
first maximizes correct-pitch pairs, then all onset pairs, then minimizes total
absolute onset error. A time-matched pitch outside tolerance is wrong, not
both missed and extra. Timing is the signed median and nearest-rank 90th
percentile absolute error for correct matches, in ms. The *agreed* subset uses
annotator onsets within 35 ms and one semitone, averaging their onset and pitch.
It counts an unmatched start as an extra only inside the shared sustain, more
than 100 ms after the mean onset and 25 ms before the earlier end. Individual
annotator rows count all unmatched starts. The held-out group contains 16
singers not used for choosing this change; see `GROUPS` in the script.

| Input / reference | Missed / extra / wrong, before → after | Median / p90 ms, before → after |
| --- | ---: | ---: |
| Clip 10, A1 | 6 / 23 / 6 → 6 / 13 / 6 | +59 / 91 → +52 / 75 |
| Clip 10, A2 | 3 / 28 / 5 → 3 / 18 / 5 | +43 / 86 → +47 / 75 |
| Clip 10, agreed (21 starts) | 2 / 7 / 2 → 2 / 2 / 1 | +46 / 85 → +46 / 75 |
| Development, agreed (440 starts) | 40 / 254 / 46 → 47 / 203 / 58 | +44 / 80 → +40 / 79 |
| Held-out, A1 | 144 / 703 / 133 → 143 / 566 / 131 | +48 / 85 → +41 / 80 |
| Held-out, A2 | 114 / 803 / 111 → 119 / 672 / 119 | +45 / 84 → +40 / 78 |
| Held-out, agreed (623 starts) | 61 / 323 / 76 → 54 / 281 / 88 | +47 / 83 → +41 / 76 |
| Held-out with click, agreed | 68 / 348 / 77 → 59 / 270 / 89 | +49 / 83 → +41 / 78 |

The fixed build emits 42 starts on clip 10. Across held-out singers, it emits
fewer extra starts and correct matches arrive sooner. It misses fewer agreed
starts but gets more of their pitches wrong. Measured against A2 alone, it
misses five more starts.

The engine tests feed the rendered FF click directly to capture: the baseline
made five starts on click alone, the fix makes none and does not retrigger a
sustained vowel under the same click. DSP regressions also keep quiet 185 Hz
and 250 Hz vowels from retriggering under the scorer's click mix. Fake stereo
device capture records the same pitch sequence as direct DSP, including a
repeated key. A separate
44.1 kHz fixture measures a DSP decision at frame 1499 (~34 ms), followed by
37 frames to publish the 64-frame input block and either 0 or 512 more frames
for a 64- or 1024-frame output callback, respectively. The mixer adds 44
frames in both cases. These are simulated buffer delays, not device latency.

The extra fallback search costs CPU on low or noisy input, on the worker rather
than an audio callback. On this machine the 96 kHz low-note stress fixture's
mean estimate time went from 4.20 ms to 5.51 ms per 10 ms hop, with an observed
maximum of 5.61 ms after the fix. This is not a realtime guarantee.
