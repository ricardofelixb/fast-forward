# Original factory drum sounds

These fifteen single voices use Fast Forward's stock synth blocks. The graphs, names and settings were made for this library, without samples, outside presets or kits. The preview pitches below are reference notes, not pad assignments; notes on a track still play at their written pitch.

| Preview MIDI note | Patch | Design and use |
| --- | --- | --- |
| 36 | `sinking-hide` | A 26-semitone envelope bends a sine into a rounded low tail. Leave space around it in a sparse kick pattern. |
| 36 | `blunt-foot` | A quickly falling triangle runs through a low-pass and drive. Its short, rough thump fits under busier bass parts. |
| 36 | `ticking-root` | A brief high-passed noise tick sits over a falling sine tuned below the note. Use where the kick's timing needs to cut through. |
| 38 | `grain-snap` | High-passed noise carries the crack; a triangle body drops out well before the noise. Use for a sharp backbeat. |
| 38 | `taut-shell` | Two inharmonic sines ring longer than the band-passed noise above them. Use for a backbeat with a pitched body. |
| 38 | `brushed-rim` | A brief triangle marks the stroke before a slower band-passed noise envelope opens and decays. Use for soft ghost notes. |
| 42 | `tight-fizz` | A high-pass leaves the bright edge of a tightly gated noise burst. Use for closed sixteenths. |
| 42 | `tilted-spray` | A falling envelope pulls the cutoff of a resonant band-pass down through noise. Use for offbeat hat accents that darken as they decay. |
| 42 | `hanging-silk` | High-passed noise and a soft square edge continue under a longer release. Use as the open hit in a closed-hat pattern. |
| 45 | `deep-clay` | A low sine and its octave triangle fall by different intervals under a broad amp envelope. Use for the low note of a fill. |
| 45 | `twin-skin` | Two falling sine partials have separate decays; the higher mode drops away first. Use for a ringing mid-tom accent. |
| 45 | `dry-cup` | A short triangle bend and a little noise strike a pitch-tracked band-pass. Use for quick, hollow fill notes. |
| 60 | `wood-fleck` | A triangle knock outlasts a higher sine tick, both cut short. Use for a syncopated woodblock-like accent. |
| 60 | `sand-stitch` | A fast triangle LFO moves a noise band under a slightly softened attack. Use as a shaker between stronger hits. |
| 60 | `bright-rivet` | Two offset sines ring out past a fast high triangle strike. Use for a metallic punctuation that leaves room for the next beat. |

## Render comparison

Render the table in order, one hit per second, at 120 BPM, velocity 100 and a quarter-beat gate. With the limiter off at 48 kHz, the measured peaks were −16.32 to −12.48 dBFS, with no clipped samples. The automated oracle includes the onset and release (first 500 ms), compares all 105 pairs after unit-RMS normalization, and checks that two previews rendered from reset match sample for sample.

The adjacent distinctions below come from the renders' spectra and envelopes. Durations are the ends of the last 10 ms RMS windows within 20 dB of each hit's loudest window. The by-ear comparison was waived and was not performed. The automated checks still apply.

| Trio | Compare the neighbors |
| --- | --- |
| Kicks | `sinking-hide` has the darkest bend (93 Hz centroid, 180 ms); `blunt-foot` is harder and half as long (131 Hz, 90 ms); `ticking-root` adds a brighter onset over a longer sub (365 Hz, 200 ms). |
| Snares | `grain-snap` is the brightest and quickest (12.5 kHz, 90 ms); `taut-shell` has more low ring (2.2 kHz, 110 ms); `brushed-rim` has a softer onset and longer wash (4.8 kHz, 190 ms). |
| Hats | `tight-fizz` is a dry hiss (14.1 kHz, 40 ms); `tilted-spray` is darker and sweeps down (8.0 kHz, 70 ms); `hanging-silk` returns to a bright band but hangs much longer (13.3 kHz, 290 ms). |
| Toms | `deep-clay` has a broad low fall (180 ms); `twin-skin` starts with two distinct resonances and has a shorter body (150 ms); `dry-cup` is brighter and much shorter (1.3 kHz, 60 ms). |
| Percussion | `wood-fleck` is a short two-tone knock (50 ms); `sand-stitch` is a broader noise stroke (6.6 kHz, 80 ms); `bright-rivet` returns to distinct tones and rings longest (110 ms). |
