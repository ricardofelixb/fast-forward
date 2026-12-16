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

## Retest after the rearm and bleed fixes

Fast Forward `282a160b`, same Omarchy, PipeWire, Codex text helper, fixture and Steinberg channel 1 with headphones. The stream ran at 48 kHz with a 256-frame buffer. Stock voice sharing was not verified.

The independent null sinks trial detected all ten synthetic phrases, each at target +0.021 beat with 21 ms uncertainty. Rejected: 0 bleed, 10 quiet, 0 refractory, 0 short. The direct virtual loopback produced no false cues over 16.5 seconds.

The first headphone retest missed all ten cues. Rejected: 0 bleed, 21 quiet, 0 refractory, 0 short. A separate input level check during speech showed channel 1 at −63.8 dBFS median and −47.3 dBFS peak, channel 2 peaking at −85.2 dBFS, and channel 3 silent.

The user confirmed speaking and retried with a stronger signal. All ten still missed. Rejected: 0 bleed, 38 quiet, 0 refractory, 0 short.

| Target beat | First headphone retest | Stronger-signal retest | Channel 1 peak in stronger-signal window, dBFS |
| ---: | --- | --- | ---: |
| 0 | Miss | Miss | −50.9 |
| 4 | Miss | Miss | −52.0 |
| 8 | Miss | Miss | −53.2 |
| 12 | Miss | Miss | −51.3 |
| 16 | Miss | Miss | −51.2 |
| 20 | Miss | Miss | −53.5 |
| 24 | Miss | Miss | −51.3 |
| 28 | Miss | Miss | −50.3 |
| 0 | Miss | Miss | −51.8 |
| 4 | Miss | Miss | −50.5 |

These are input peaks, not the detector's 10 ms in-band RMS levels. Cleanup passed after all runs. The speaker phase was deferred.

Result: fail
