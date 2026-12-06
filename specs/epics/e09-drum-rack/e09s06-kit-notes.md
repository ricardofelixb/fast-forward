# Studio, Boom, Chip and Velvet: sound notes

## Provenance

These are original Fast Forward graphs written for this story: built-in oscillators, white noise, filters, envelopes, amps and one delay. No recordings, vendor presets or external assets. All four maps share `hit-studio-rim`, `hit-studio-clap`, `hit-studio-tom` and `hit-studio-open-hat`. The rim mixes a pulse and noise through a resonant bandpass. The clap adds an 18 ms repeat to bandpassed noise. The two tom notes send different pitches to one downward-sweeping triangle. The open hat is a longer highpassed noise burst on its own pad; there is no choke group.

| Kit | Kick | Snare | Closed hat |
| --- | --- | --- | --- |
| Studio | Sine body with a quick pitch drop and a short, lowpassed noise transient. | Dry highpassed noise over a triangle body. | Short highpassed noise. |
| Boom | Sine drops 28 semitones into sub, with a long envelope and release. | Lower-pitched sine under lowpassed noise. | Lower bandpass and a gentler attack. |
| Chip | Short square pulse with a falling pitch and lowpass to keep the edge in check. | A slow square steps the noise highpass against a triangle body. | Highpassed square and triangle, a fifth apart, with the shortest decay. |
| Velvet | Lowpassed triangle with a smaller pitch drop and slower attack. | Lowpassed noise with a slow rise for a brushed sound. | Bandpassed noise that swells rather than ticks. |

## Measured comparison

The isolated hits use the mapped note at velocity 100, held for 2.5 seconds at 48 kHz with the limiter off. Attack is time to 90% of peak. Decay is time from that point to the last sample above −20 dB relative to peak. Centroid is from `ff measure`. Values are rounded; they are not snapshot targets.

| Kit | Kick: attack / decay / centroid | Snare: attack / decay / centroid | Closed hat: attack / decay / centroid | Groove peak / loudness |
| --- | ---: | ---: | ---: | ---: |
| Studio | 1.8 ms / 98 ms / 73 Hz | 3.0 ms / 92 ms / 12,007 Hz | 1.2 ms / 42 ms / 14,177 Hz | −10.5 dBFS / −25.4 LUFS |
| Boom | 4.1 ms / 527 ms / 63 Hz | 10.3 ms / 151 ms / 2,110 Hz | 15.6 ms / 64 ms / 6,584 Hz | −11.2 dBFS / −24.2 LUFS |
| Chip | 1.0 ms / 54 ms / 658 Hz | 4.4 ms / 107 ms / 12,663 Hz | 1.4 ms / 21 ms / 7,226 Hz | −12.4 dBFS / −27.9 LUFS |
| Velvet | 13.2 ms / 193 ms / 85 Hz | 50.4 ms / 114 ms / 1,716 Hz | 32.0 ms / 76 ms / 8,167 Hz | −13.7 dBFS / −29.0 LUFS |

Isolated peaks across all 32 pads range from −21.9 to −13.2 dBFS. All pads fall below −50 dBFS by two seconds while still held. The two-second groove is identical across families (120 BPM, kick on beats 0 and 2, snare on 1 and 3, closed hat each half beat; each note held about 120 ms). Rendering twice from a copied executable gave byte-identical WAVs per family with no clips and no limiter. The audition mixer also produced repeatable, unclipped previews with the limiter off.

## Listening pass

The by-ear follow-up for Studio, Boom, Chip and Velvet was waived and was not performed. The measurements give two useful A/B checks for optional playback: Studio and Chip have similarly bright snares, so compare the short square kick against the lower sine kick and the length of the hats. Boom and Velvet both have darker snares; compare the sub that lingers in Boom against Velvet's slower snare and hat attacks.

- For the live check, start `ff serve --no-midi` with audio enabled. Run `ff kit audition factory:rack-studio`, then repeat for `rack-boom`, `rack-chip` and `rack-velvet`. Add `--pad 36`, `--pad 38` or `--pad 42` for the signature hits, and use 37, 39, 45, 46 and 50 to check the shared accents. The two tom notes should differ in pitch.
- For level-matched A/B, use the same two-second groove in all four renders and apply only a constant gain of `−24 − lufs` dB to each (no compression or limiter). Match isolated notes at −12 dBFS peak. Listen at a fixed playback volume, preferably on headphones or speakers that reproduce Boom's low end.
