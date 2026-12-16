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

These are input peaks, not the detector's 10 ms in-band RMS levels. Cleanup passed after all runs. The speaker phase was deferred. Both earlier hardware attempts failed acceptance.

## Retest with detector gain

Fast Forward `9a03b603`, Omarchy, PipeWire `1.6.12`, 48 kHz with a 256-frame buffer. Steinberg UR28M Analog Surround 2.1 channel 1, with +20 dB detector-only gain. The isolated fixture ran at 120 BPM with loop `0..32`.

### Headphones

Playback started at beat 26. Stock Codex CLI `0.177.4` ran in text mode. A local helper invoked `listen --cue latest` for each trial. Concurrent Codex voice input and mic sharing remain unverified. Cue `q1` was not scored.

| Target beat | Cue beat | Cue ID | Uncertainty in ms |
| ---: | ---: | :--- | ---: |
| 0 | 0.035 | `q2` | 21 |
| 4 | 3.997 | `q3` | 21 |
| 8 | 8.015 | `q4` | 21 |
| 12 | 11.996 | `q5` | 21 |
| 16 | 16.115 | `q6` | 21 |
| 20 | 20.135 | `q7` | 21 |
| 24 | 24.057 | `q8` | 21 |
| 28 | 28.016 | `q9` | 21 |
| 0 | 0.075 | `q10` | 21 |
| 4 | 4.115 | `q11` | 21 |

All ten landed within 0.5 beat. Rejected: 0 bleed, 15 quiet, 13 refractory, 0 short. The cue list cleared, no project or cache files changed, and no WAVs remained.

A separate trial with independent PipeWire sinks used synthetic espeak-ng "right there" phrases at the measured low peaks and the same +20 dB detector gain. It detected ten of ten phrases.

### Speakers

The user confirmed speaker playback. PipeWire routed audio through Omarchy's parametric EQ to the Steinberg UR28M. The setup and +20 dB detector gain were unchanged. Playback started at beat 0 and ran continuously for 120 seconds with nobody speaking. The user checked distinct cue IDs every 10 seconds and found zero throughout. Rejected: 0 bleed, 0 quiet, 0 refractory, 1 short.

`cue disable` cleared the cue list. No project or cache files changed, no WAVs remained, and the isolated server exited.

Result: pass
