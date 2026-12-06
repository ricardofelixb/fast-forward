# Punch, Dust, Metal and Glass: sound notes

These graphs were written from scratch with Fast Forward's oscillators, noise, filters, envelopes, amps and drive. No recordings, vendor presets or external assets. The four new maps reuse Studio's rim, clap, open hat and tom graphs. Each new graph is a kick, snare or closed hat used in one of the new maps.

| Kit | Kick | Snare | Closed hat |
| --- | --- | --- | --- |
| Punch | Steep sine pitch drop into a short amp envelope and drive. The lowpass sits before the amp and drive. | Triangle body and bandpassed noise hit together, then cut off quickly. | Tight burst of highpassed noise. |
| Dust | Triangle through a 122 Hz lowpass, with a softer onset. | Noise narrowed around 760 Hz, then lowpassed to darken the tail. | Short bandpassed noise with the top rolled off for a papery tick. |
| Metal | Falling sine with an offset second sine that keeps ringing as the first settles. | Three inharmonic sine partials plus resonant bandpassed noise on a long decay. | Two offset square waves and noise through a resonant bandpass. |
| Glass | Light sine with an 8-semitone drop and little sustain. | Upper triangle and sine partials with a short highpassed noise accent on the attack. | A pitched sine and triangle a fifth apart, highpassed with a longer decay than the noise hats. |

## Measured contrast

Isolated hits use velocity 100, held for 2.5 seconds at 48 kHz with the limiter off. Attack is time to 90% of peak, decay is from that point to the last crossing of −20 dB relative to peak, and centroid is from `ff measure`. These are rounded measurements, not snapshot targets.

| Kit | Kick: attack / decay / centroid | Snare: attack / decay / centroid | Closed hat: attack / decay / centroid | Shared groove peak / loudness |
| --- | ---: | ---: | ---: | ---: |
| Studio | 1.8 ms / 98.3 ms / 73 Hz | 3.0 ms / 92.0 ms / 12,007 Hz | 1.2 ms / 41.6 ms / 14,177 Hz | −9.5 dBFS / −25.4 LUFS |
| Boom | 4.1 ms / 527.1 ms / 63 Hz | 10.3 ms / 150.8 ms / 2,110 Hz | 15.6 ms / 64.4 ms / 6,584 Hz | −11.1 dBFS / −24.2 LUFS |
| Chip | 1.0 ms / 54.3 ms / 658 Hz | 4.4 ms / 107.1 ms / 12,663 Hz | 1.4 ms / 20.5 ms / 7,226 Hz | −12.4 dBFS / −27.9 LUFS |
| Velvet | 13.2 ms / 192.8 ms / 85 Hz | 50.4 ms / 113.8 ms / 1,716 Hz | 32.0 ms / 76.4 ms / 8,167 Hz | −14.4 dBFS / −28.9 LUFS |
| Punch | 1.0 ms / 50.4 ms / 124 Hz | 3.0 ms / 34.5 ms / 5,763 Hz | 1.2 ms / 24.7 ms / 15,037 Hz | −8.5 dBFS / −26.8 LUFS |
| Dust | 11.4 ms / 111.5 ms / 61 Hz | 13.3 ms / 95.9 ms / 1,303 Hz | 3.1 ms / 33.6 ms / 3,879 Hz | −11.6 dBFS / −29.7 LUFS |
| Metal | 1.9 ms / 152.9 ms / 77 Hz | 3.0 ms / 215.6 ms / 4,265 Hz | 4.9 ms / 65.3 ms / 7,855 Hz | −6.4 dBFS / −23.1 LUFS |
| Glass | 2.6 ms / 86.7 ms / 84 Hz | 4.8 ms / 154.4 ms / 10,485 Hz | 2.8 ms / 153.0 ms / 4,208 Hz | −7.5 dBFS / −18.6 LUFS |

For each pair, take the largest of six decay and centroid ratios (larger divided by smaller, across the three hits). The first pass's closest pair was Studio and Punch at 1.78×. Shortening both Punch envelopes, steepening its kick drop and increasing drive, and lowering its snare bandpass moved that pair to 2.67×. Punch's snare now decays in 34.5 ms against Studio's 92.0 ms. The closest pair after that adjustment is Velvet and Dust at 2.27×: compare Velvet's slow hat swell with Dust's shorter, darker tick. Metal and Glass both have ringing hits; compare Metal's longer snare with Glass's longer pitched hat.

## Listening pass

The by-ear gate was waived for all eight kits, including the first-four follow-up. Listening was not performed; the contrast above is measured. All automated checks are unchanged.

For optional playback, use the exact shared two-second loop: 120 BPM, kick on beats 0 and 2, snare on 1 and 3 (both velocity 100), closed hat every half beat at velocity 80; all hits held for 0.24 beats. The CLI regression renders this same loop for all eight maps with the limiter off and verifies byte-identical rerenders and repeatable measurements. For the A/B, apply only `−24 − lufs` dB of gain to each rendered loop and keep playback volume fixed. Start with Studio/Punch, Velvet/Dust and Metal/Glass, then compare all eight.

The CLI round trip copies Dust into a project kit and replaces its snare with a project patch that plays the existing test WAV. Each pad has its own render slot with a silent guard. Only the snare changes; the notes are unchanged, and undo restores both the original kit map and audio.
