# Factory content contract

All eight kits populate the same eight input notes. The map supplies both label and play pitch. Note numbers are authoritative: 36 kick, 37 rim, 38 snare, 39 clap, 42 closed hat, 45 low tom, 46 open hat, 50 high tom. Other keys stay silent. Hats are independent. The two toms may share one ordinary graph with different play pitches. Play pitches may differ between kits, receive roles may not.

Author the JSON graphs from scratch with the existing osc, noise, filter, env, amp and optional existing effects. No sampled recordings, vendor references, copied presets, new DSP, placeholder aliases or new packages. Stock hits must respond to velocity and decay at a held note. Keep an authorship note explaining each family's oscillator/noise, envelope and filtering choices. Use stable `rack-<family>` kit names and `hit-<family>-<role>` support patch names. Share accents between families by referencing one definition; only ship a new graph when an audible role needs it. Every support graph must be reachable from a shipped map in the same PR. Budget at most four new shared accent graphs (rim, clap, tom, open hat) plus three signature graphs per family (kick, snare, closed hat): at most 28 support voices total, not a quota. They remain assignable outside the rack. Do not count them toward e10's 66 named patches.

For every factory pad, render a short isolated hit at velocity 100 at its mapped play pitch: finite, audible peak between -30 and -1 dBFS, decay to below -50 dBFS within 2 s without relying on clipping. Render the same fixed preview groove per kit with no limiter reduction required to hide clipping; identical rerender and zero clipped samples. Compare isolated kick/snare/hat features at equal velocity (attack, decay to -20 dB relative, spectral centroid); each pair of kits must differ on at least one role by at least 25% in decay or centroid. Listen to the eight grooves level-matched as well: name what distinguishes each pair that sounds close. No snapshots of floating-point spectra as substitutes for listening.

## Shipped kits

- `rack-studio`, `rack-boom`, `rack-chip`, `rack-velvet` ([sound notes](e09s06-kit-notes.md))
- `rack-punch`, `rack-dust`, `rack-metal`, `rack-glass` ([sound notes](e09s07-kit-notes.md))

The eight maps contain 64 pads and reference 28 graphs: three signature hits per kit and the same four Studio accents (rim, clap, tom and open hat). The low and high toms play the shared graph at MIDI pitches 43 and 50, respectively.

The by-ear check was waived for these eight kits and was not performed. The automated acceptance checks were not waived.
