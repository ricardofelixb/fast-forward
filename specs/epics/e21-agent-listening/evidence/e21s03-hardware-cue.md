# Speech cue hardware trial

## First attempt

- Fast Forward `3137d2e3`, Omarchy, PipeWire `1.6.12`.
- Steinberg UR28M Analog Surround 2.1, channel 1, headphones confirmed ready.
- Stock Codex CLI `0.177.4` in text mode. A helper ran `listen --cue latest`. Stock voice input and mic sharing were not verified.
- Trial fixture at 120 BPM, loop `0..32`, starting at beat 26. Each high note was a target, two seconds apart.

| Target beat | Cue beat | Uncertainty in ms |
| ---: | ---: | ---: |
| 0 | Miss | |
| 4 | 3.605 | 21 |
| 8 | Miss | |
| 12 | 12.209 | 21 |
| 16 | 16.146 | 21 |
| 20 | 20.125 | 21 |
| 24 | Miss | |
| 28 | Miss | |
| 0 | Miss | |
| 4 | Miss | |

Four of ten cues landed within 0.5 beat. Rejected: 1 bleed, 9 quiet, 10 refractory, 1 short. The speaker phase was deferred. `cue disable` cleared the cues, and no WAVs remained or project/cache files changed.

A separate isolated PipeWire trial used independent null sinks and a 760 Hz synthetic input, amplitude 0.2, 350 ms onsets at 1 second and then every 2 seconds. The trial fixture started at beat 0. All ten bursts were rejected as bleed even though the sinks shared no audio.

Result: fail
