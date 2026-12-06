# Drum render review

See [Factory voice provenance](PROVENANCE.md#drums) for the graphs, reference pitches and intended uses.

Render the provenance table in order, one hit per second, at 120 BPM, velocity 100 and a quarter-beat gate. With the limiter off at 48 kHz, the measured peaks were −16.32 to −12.48 dBFS, with no clipped samples. The automated oracle includes the onset and release (first 500 ms), compares all 105 pairs after unit-RMS normalization, and checks that two previews rendered from reset match sample for sample.

The adjacent distinctions below come from the renders' spectra and envelopes. Durations are the ends of the last 10 ms RMS windows within 20 dB of each hit's loudest window. The by-ear comparison was waived and was not performed. The automated checks still apply.

| Trio | Compare the neighbors |
| --- | --- |
| Kicks | `sinking-hide` has the darkest bend (93 Hz centroid, 180 ms); `blunt-foot` is harder and half as long (131 Hz, 90 ms); `ticking-root` adds a brighter onset over a longer sub (365 Hz, 200 ms). |
| Snares | `grain-snap` is the brightest and quickest (12.5 kHz, 90 ms); `taut-shell` has more low ring (2.2 kHz, 110 ms); `brushed-rim` has a softer onset and longer wash (4.8 kHz, 190 ms). |
| Hats | `tight-fizz` is a dry hiss (14.1 kHz, 40 ms); `tilted-spray` is darker and sweeps down (8.0 kHz, 70 ms); `hanging-silk` returns to a bright band but hangs much longer (13.3 kHz, 290 ms). |
| Toms | `deep-clay` has a broad low fall (180 ms); `twin-skin` starts with two distinct resonances and has a shorter body (150 ms); `dry-cup` is brighter and much shorter (1.3 kHz, 60 ms). |
| Percussion | `wood-fleck` is a short two-tone knock (50 ms); `sand-stitch` is a broader noise stroke (6.6 kHz, 80 ms); `bright-rivet` returns to distinct tones and rings longest (110 ms). |
