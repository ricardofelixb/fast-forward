# Komplete Kontrol keyboards

Fast Forward supports the Native Instruments Komplete Kontrol M32, A25, A49 and A61 on Linux. The M32 is the verified model; the A-series is recognized but not yet verified on hardware. Check the `verified` flag in `controller status` for the current build.

## Setup and status

Run `fast-forward controller setup` once per machine to install the udev rule for buttons, knobs, LEDs and screen. It needs no running session and may ask for administrator approval. Add `--print` to copy the udev rule without installing it. After that, just plug in the keyboard and open the window or run `fast-forward serve`. No per-session command, MIDI learn or replug setup is needed. The controller doesn't run with `--no-midi` or `-p`.

The keys and touch strips arrive as normal MIDI and need no controller setup. Fast Forward uses the notes but currently ignores pitch bend and modulation. Octave buttons are handled by the keyboard itself.

Run `fast-forward controller status --json` even when no session is running. `rule_installed` reports whether the rule is installed; `devices` is empty if no supported keyboard was found. For each device, `ok` means accessible, `denied` means the node exists but can't be opened, and `missing` means it disappeared after discovery. If access is denied, check the rule and the active desktop login. There's no window popup for a missing rule.

In a live session, `fast-forward status --json` reports `controller.state`: `disabled` when MIDI is off, `absent` when no supported keyboard is found, `no_access` when the session can't open it, `busy` when another session has it, and `connected` when the session has it. Close the other session normally to release the device. A clean exit returns the knobs to MIDI mode, turns the LEDs off and clears the screen.

## Buttons

| Control | Action |
| --- | --- |
| PLAY / SHIFT+PLAY | Toggle play and pause / start playing from the enabled loop start, or beat 0. |
| STOP | Pause; when already stopped, return to the enabled loop start or beat 0. |
| REC / SHIFT+REC | Start or finish a take / toggle the live count-in. |
| LOOP / METRO / TEMPO | Toggle the loop / toggle the metronome / tap at least twice to set tempo. A gap over two seconds starts a new tap run. SHIFT+TEMPO also taps. |
| UNDO / SHIFT+UNDO | Undo / redo, sharing the same history as the window and CLI. |
| QUANTIZE | Quantize selected notes in the window's piano roll. |
| M / S | Previous / next knob page. |
| SHIFT+M / SHIFT+S | Toggle mute / solo on the armed track. The M and S LEDs indicate those states. |
| PRESET Up / Down | Load the next / previous preset. |
| 4-D encoder turn | Arm a note track. Audio tracks are skipped. |
| 4-D encoder pushes / press | Arrow keys / Enter in the focused window. In `serve`, Up and Down arm note tracks; the other pushes and press do nothing. |
| TRACK | Toggle the track list on the keyboard screen. `>` marks the armed track; `M` and `S` mark mute and solo. |
| PLUG-IN | Open or close the armed track's CLAP editor or, in the window, the built-in patch panel. |
| SHIFT+PLUG-IN | Toggle the knobs between host control and MIDI CC 14–21. Fast Forward ignores those CCs; press again to return to host control. |
| BROWSER | Open the window's sound picker. Use the 4-D pushes to move and press to confirm. |

BROWSER and QUANTIZE show `Open the window` in `serve`. PLUG-IN on a built-in patch in `serve` shows `No plugin editor`. SCALE, ARP, IDEAS and SHIFT+QUANTIZE have no action.

With the count-in on, REC from stopped plays four clicks before recording. The REC LED blinks during the count-in. This is live-only and doesn't add a bar to the song or render.

## Knobs, screen and presets

- Knobs follow the armed note track. They move values relative to their current setting, so the value doesn't jump when you switch tracks or pages. A turn is one undo step. Each track remembers its page in the session.
- Built-in patches put Cutoff, Reso, Attack, Decay, Sustain, Release, LFO Rate and Gain first where present. Other eligible controls fill gaps and later pages in block order. Sample and modulation selectors aren't mapped, and drum kits have no knob pages. Turning a knob on a factory patch makes an editable `<name>-1` copy (or uses the next free suffix) and assigns it in the same undo step. Undo restores the factory patch.
- CLAP instruments expose their automatable parameters, eight per page. The instrument's editor follows the changes.
- The screen shows the sound, page, short parameter names, values and bars. Touch or turn a knob for a larger readout that lingers briefly after release. It also shows the track list and short status messages.
- Each preset press is undoable. PRESET Up and Down wrap within the same built-in sound kind, or step through the instrument's CLAP presets in category and name order. The session remembers the last CLAP preset picked on each track. The screen can show `Indexing presets…` or `No presets`.

## Limits

No knob control for effects, returns, the mixer or audio tracks; no recording knob moves into automation. There are no user mappings, configuration files or per-device settings. Komplete Kontrol S-series, Maschine, Traktor, NI host/NKS integration and any A-series light guide are outside this support. Fast Forward installs its own udev rule; an upstream systemd hardware database entry is a separate follow-up.
