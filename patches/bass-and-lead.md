# Bass and lead render review

See [Factory voice provenance](PROVENANCE.md#basses-and-leads) for the graphs and their intended uses.

## Closest pairs

For each voice, render a one-second note (two beats at 120 BPM), then two seconds of release, at MIDI 36 for bass and 60 for lead. Use velocity 100, unity track and master gain, and no limiter. The 18 single-note peaks range from −15.95 to −5.80 dBFS.

Match held-note RMS. Rank pairs within each category by Euclidean distance over `log2(centroid Hz)`, `attack seconds / 0.1`, and `log2(max(0.01, late/early RMS))`. The centroid is power-weighted across 4096-sample Hann windows with 50% overlap, excluding windows below −60 dB relative to held RMS. Attack is the first 10 ms bin to reach half of peak bin RMS. Compare late (700–1000 ms) to early (0–300 ms).

| Pair in level-matched A/B playback | Centroid | Attack | Late/early RMS | Distinction |
| --- | --- | --- | --- | --- |
| `twin-grain` / `slow-throat` (distance 0.229) | 125.9 / 124.2 Hz | 10 / 30 ms | 0.875 / 0.811 | `twin-grain` starts bright and its partials beat; `slow-throat` starts dark, opens into a resonant swell, then closes partway. |
| `curled-wire` / `dusk-whistle` (distance 0.209) | 271.6 / 263.4 Hz | 20 / 40 ms | 0.956 / 0.928 | `curled-wire` bends the fundamental and its harmonics throughout the note; `dusk-whistle` holds pitch steady and puts a fading band of noise around the onset. |
