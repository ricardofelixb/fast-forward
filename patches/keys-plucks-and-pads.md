# Original factory keys, plucks and pads

These graphs were built for Fast Forward with its stock blocks and no samples or outside presets.

## Keys

| Articulation | Patch | Design and use |
| --- | --- | --- |
| Short/dry | `chalk-tine` | A separate fast envelope cuts off the high triangle tine over a sine body. Use for sharp chord attacks without a bright sustain. |
| Short/dry | `muted-prism` | A short filter envelope closes a tracked low-pass on a saw before the amp decays. Play syncopated chord stabs. |
| Short/dry | `dry-reed` | A band-pass brings out the square's upper harmonics; a rounded attack and short release separate close voicings. |
| Resonant/layered | `twin-chime` | A slightly sharp octave sine beats against the fundamental as both decay into a small room. Use for open voicings. |
| Resonant/layered | `hollow-board` | A resonant low-pass softens a square over a triangle sub; the initial knock recedes to a held body. Use for low chord accents. |
| Resonant/layered | `low-glass` | A low sine under a triangle fifth runs through mild drive and a longer release. Use for legato chord changes with weight. |
| Moving/spatial | `wavering-bell` | A sine LFO bends the high fifth more than the root, widening their interval in motion. Leave room around sparse chords. |
| Moving/spatial | `trailing-felt` | A low-passed triangle leaves a quarter-second echo after its short body. Use for broken chords with deliberate gaps. |
| Moving/spatial | `breathing-keys` | A triangle LFO sweeps noise and a triangle through a resonant filter into a damp room. Use for sustained chords that still speak promptly. |

## Plucks

| Articulation | Patch | Design and use |
| --- | --- | --- |
| Short/dry | `pin-drop` | A fast upper sine pulse rings over a slightly longer root sine. Use to mark a beat without filling the gap after it. |
| Short/dry | `clipped-string` | A saw starts bright, then a tracked low-pass closes before the amp reaches zero. Play picked eighth notes. |
| Short/dry | `cork-tick` | A band-pass blends a triangle and a burst of noise. Use for short tuned percussion. |
| Resonant/layered | `paired-wire` | A flat triangle and sharp saw beat as their shared envelope decays. Use for double-course-style arpeggios. |
| Resonant/layered | `amber-tooth` | A low sine supports a filtered saw; drive roughens the long initial decay. Use for plucked low-mid counterlines. |
| Resonant/layered | `hollow-pin` | A resonant band-pass brings a square and a sine fifth together; both decay to zero. Use for woody, pitched accents. |
| Moving/spatial | `skipping-thread` | A triangle and upper sine fifth drop out quickly, leaving closely spaced delay taps. Use for sparse, offbeat figures. |
| Moving/spatial | `drifting-pick` | An envelope pulls two partials down by different intervals into a brief unbent decay. Use for falling accents. |
| Moving/spatial | `fading-spark` | A high-pass sends the saw's edge and a touch of noise into a large reverb. Use for bright pickups with room to ring. |

## Render review

At MIDI 60, velocity 100, 120 BPM, with a one-second hold and two seconds of tail; master limiter off. The DSP test checks the s06 single-note peak range (−18 to −3 dBFS) and compares every pair within each new category after unit-RMS normalization. Chords use MIDI 60/64/67, held together, at the same velocity.

Nearest pairs use the s06 distance: Euclidean distance over log₂(power centroid in Hz), 10 ms half-peak attack time divided by 0.1 s, and log₂(late/early RMS, floored at 0.01). Late is 700–1000 ms and early is 0–300 ms while held. Centroid uses the left channel, 4096-sample Hann windows with 50% overlap, skipping windows 60 dB below the held RMS. These distances flag pairs to review, not a similarity threshold.

- **Keys:** Peaks −17.55 to −12.97 dBFS; chord peaks 0.329–0.619 of full scale. Closest: `muted-prism` / `wavering-bell` (0.107). The saw's brief filter opening and the sines' continuing pitch motion separate them. Next: `chalk-tine` / `trailing-felt` (0.167), a high strike versus delayed repeats; `chalk-tine` / `muted-prism` (0.207), a separately enveloped overtone versus a single filtered saw.
- **Plucks:** Peaks −17.39 to −8.66 dBFS; late/early held RMS 0.000–0.035. Closest: `clipped-string` / `cork-tick` (0.124), a closing low-pass versus a short band-passed noise strike. Next: `pin-drop` / `amber-tooth` (0.145), a short sine ping versus a driven low layer with a longer decay; `skipping-thread` / `drifting-pick` (0.387), discrete echoes versus a continuous pitch fall.
