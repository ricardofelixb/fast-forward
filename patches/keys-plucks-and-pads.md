# Keys, plucks and pads render review

See [Factory voice provenance](PROVENANCE.md#keys-plucks-and-pads) for the graphs and their intended uses.

At MIDI 60, velocity 100, 120 BPM, with a one-second hold and two seconds of tail; master limiter off. The DSP test checks the s06 single-note peak range (−18 to −3 dBFS) and compares every pair within each new category after unit-RMS normalization. Chords use MIDI 60/64/67, held together, at the same velocity.

Nearest pairs use the s06 distance: Euclidean distance over log₂(power centroid in Hz), 10 ms half-peak attack time divided by 0.1 s, and log₂(late/early RMS, floored at 0.01). Late is 700–1000 ms and early is 0–300 ms while held. Centroid uses the left channel, 4096-sample Hann windows with 50% overlap, skipping windows 60 dB below the held RMS. These distances flag pairs to review, not a similarity threshold.

- **Keys:** Peaks −17.55 to −12.97 dBFS; chord peaks 0.329–0.619 of full scale. Closest: `muted-prism` / `wavering-bell` (0.107). The saw's brief filter opening and the sines' continuing pitch motion separate them. Next: `chalk-tine` / `trailing-felt` (0.167), a high strike versus delayed repeats; `chalk-tine` / `muted-prism` (0.207), a separately enveloped overtone versus a single filtered saw.
- **Plucks:** Peaks −17.39 to −8.66 dBFS; late/early held RMS 0.000–0.035. Closest: `clipped-string` / `cork-tick` (0.124), a closing low-pass versus a short band-passed noise strike. Next: `pin-drop` / `amber-tooth` (0.145), a short sine ping versus a driven low layer with a longer decay; `skipping-thread` / `drifting-pick` (0.387), discrete echoes versus a continuous pitch fall.
- **Pads:** Peaks −15.72 to −8.72 dBFS; late/early held RMS 0.973–3.028, versus at most 0.035 for the plucks. Closest: `veiled-sine` / `muted-bank` (0.240), a quiet octave layer versus the harmonics of a low-passed saw. Next: `velvet-stack` / `slow-orbit` (0.472), detuned beating versus LFO tremolo; `split-horizon` / `shifting-mist` (0.591), a late upper fifth versus a filter sweep on saw and noise. The dry trio reached half-peak in 40–70 ms; the other pads took 110–280 ms.
