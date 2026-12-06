# Original bass and lead voices

These graphs use only Fast Forward synthesis blocks. No samples or external preset settings were used.

## Bass

| Voice | Design and use |
| --- | --- |
| `reed-bass` | A key-tracked bandpass picks the body out of a square wave. A 24 ms onset and falling sustain make it work as a held bass under a sparse beat. |
| `sinking-root` | A separate pitch envelope drops a triangle from eleven semitones above the root over 180 ms. Leave room around the first note of a phrase so the fall is audible. |
| `felt-sub` | A sine with a quiet octave overtone fades in over 110 ms and releases slowly. Use for long roots under a busier midrange. |
| `bitten-low` | A resonant lowpass takes the top off a saw before drive adds bite back. The amp drops almost to silence in 145 ms for short offbeat accents. |
| `twin-grain` | Two asymmetric detunings on lowpassed saws beat against each other without a pitch LFO. Hold the note to hear the grain shift. |
| `hollow-step` | The bare square has an 85 ms decay to zero sustain: the hit stops even when the key stays down. Use as a repeating, sharply gated bass. |
| `round-knock` | A triangle drops four semitones over 34 ms, then the amp cuts the body off. It can double a kick without leaving a sustained note underneath. |
| `slow-throat` | The saw's resonant lowpass opens over half a second before settling partway back. Use a long note to hear the tone open rather than just the level rise. |
| `restless-floor` | A triangle LFO moves both the square's lowpass cutoff and amp gain at 4.1 Hz. Use it on held notes where the repeated motion can carry the rhythm. |

## Lead

| Voice | Design and use |
| --- | --- |
| `narrow-beam` | A key-tracked highpass at 1.56 kHz strips the saw's body. Use it over a crowded mix when a melody needs the top end but not another strong fundamental. |
| `curled-wire` | A 5.4 Hz sine LFO bends the triangle by ±70 cents. Use a sustained note at the end of a phrase to expose the vibrato. |
| `split-flare` | A saw at −18 cents and a square at +23 cents beat under a shared lowpass. Use the shifting harmonics to fill space in a one-note hook. |
| `dry-edge` | A sine reinforces the saw before a fully wet drive soft-clips the combined peak. The quick amp release leaves a dry rasp for accented notes. |
| `soft-spire` | An 840 Hz lowpass smooths the saw and a 160 ms attack takes the edge off the onset. Use it for a slow, connected line. |
| `pulse-thread` | A 7.2 Hz square LFO switches the filtered square between two amp levels without changing pitch. Leave a note held to let the tremolo mark time. |
| `dusk-whistle` | A separate falling envelope gives bandpassed noise a breathy onset under the sine. Use it for a quiet melody with room around the attack. |
| `bent-glint` | An envelope brings a filtered square up from five semitones below pitch in 128 ms and opens the filter at the same time. Use it where each note should scoop into place. |
| `echo-ribbon` | A triangle and quiet fifth feed a 375 ms delay with 45% feedback. Leave gaps after notes so the dotted-eighth repeats can answer the lead at 120 BPM. |

## Closest pairs

For each voice, render a one-second note (two beats at 120 BPM), then two seconds of release, at MIDI 36 for bass and 60 for lead. Use velocity 100, unity track and master gain, and no limiter. The 18 single-note peaks range from −15.95 to −5.80 dBFS.

Match held-note RMS. Rank pairs within each category by Euclidean distance over `log2(centroid Hz)`, `attack seconds / 0.1`, and `log2(max(0.01, late/early RMS))`. The centroid is power-weighted across 4096-sample Hann windows with 50% overlap, excluding windows below −60 dB relative to held RMS. Attack is the first 10 ms bin to reach half of peak bin RMS. Compare late (700–1000 ms) to early (0–300 ms).

| Pair in level-matched A/B playback | Centroid | Attack | Late/early RMS | Distinction |
| --- | --- | --- | --- | --- |
| `twin-grain` / `slow-throat` (distance 0.229) | 125.9 / 124.2 Hz | 10 / 30 ms | 0.875 / 0.811 | `twin-grain` starts bright and its partials beat; `slow-throat` starts dark, opens into a resonant swell, then closes partway. |
| `curled-wire` / `dusk-whistle` (distance 0.209) | 271.6 / 263.4 Hz | 20 / 40 ms | 0.956 / 0.928 | `curled-wire` bends the fundamental and its harmonics throughout the note; `dusk-whistle` holds pitch steady and puts a fading band of noise around the onset. |
